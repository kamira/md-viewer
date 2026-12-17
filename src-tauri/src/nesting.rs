//! Whether a document's HTML nests too deeply to sanitize in reasonable time.
//!
//! The sanitizer's HTML parser does work for each element that grows with the
//! depth it is opened at, so a megabyte of nested `<div>`s, `>` quotes or
//! emphasis takes minutes. The check here runs the same parser, in the same
//! fragment mode, over the same HTML, but keeps only the shape of the tree and
//! stops as soon as an element lands deeper than the limit: its work is
//! bounded by the input's length times the limit. Running the real parser
//! rather than counting tags means that nothing a document can write (code
//! spans, comments, attribute values, raw text, misnested or foster-parented
//! tags) is read one way here and another way by the sanitizer.
//!
//! It also counts the elements the parser makes. Formatting elements that an
//! outer end tag closed are opened again, all of them, before the next text:
//! a few hundred `<b id=…>`s and then `<div>x</div>` again and again make
//! hundreds of elements per dozen bytes, none of them deeper than the limit.
//! Each copy carries the attributes of the element it copies, so the bytes of
//! all attributes are counted as well: one `<b title="…">` with a long title,
//! reopened again and again, makes few elements but a sanitized page that
//! grows with the square of the document.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, ExpandedName, ParseOpts, QualName, local_name, ns, parse_fragment};

use crate::limits::{MAX_NESTING, max_attribute_bytes, max_depths, max_elements};

/// The HTML is fed to the parser in pieces this long, and the depth checked
/// between them.
const CHUNK: usize = 16 * 1024;

/// Elements that never have content: they count in the rough count.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// Why a document's HTML is not given to the sanitizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TooComplex {
    /// It nests about this deep.
    Deep { depth: usize },
    /// It makes at least this many elements, or so many deep down, or copies
    /// so many attributes, that the sanitizer would take a long time or a lot
    /// of memory.
    Large { elements: usize },
}

/// Where the check stops.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The deepest an element may be.
    pub depth: usize,
    /// The most elements.
    pub elements: usize,
    /// The most the depths of all elements may add up to.
    pub depths: usize,
    /// The most bytes the attributes of all elements, names and values, may
    /// add up to.
    pub attribute_bytes: usize,
}

impl Limits {
    /// The application's limits for `html` (see [`crate::limits`]).
    pub fn for_html(html: &str) -> Self {
        Limits {
            depth: MAX_NESTING,
            elements: max_elements(html.len()),
            depths: max_depths(html.len()),
            attribute_bytes: max_attribute_bytes(html.len()),
        }
    }
}

/// What the parse made so far.
#[derive(Default)]
struct Counts {
    deepest: Cell<usize>,
    elements: Cell<usize>,
    depths: Cell<usize>,
    attribute_bytes: Cell<usize>,
}

impl Counts {
    /// Past the limits on how much there is: the rest needs no measuring.
    fn too_many(&self, limits: &Limits) -> bool {
        self.elements.get() > limits.elements
            || self.depths.get() > limits.depths
            || self.attribute_bytes.get() > limits.attribute_bytes
    }
}

/// The depth of `html`, once it is found to be deeper than `limit`; `None`
/// while it is not. Only the depth is checked.
pub fn too_deep(html: &str, limit: usize) -> Option<usize> {
    let limits = Limits {
        depth: limit,
        elements: usize::MAX,
        depths: usize::MAX,
        attribute_bytes: usize::MAX,
    };
    match check(html, limits) {
        Some(TooComplex::Deep { depth }) => Some(depth),
        _ => None,
    }
}

/// Whether `html` goes past `limits`. Either way the parse stops soon after:
/// its work stays within the input's length times the depth limit, and within
/// the limit on the depths. The depth given for a deep document is the larger
/// of where the parse stopped and a rough count of the tags, which a document
/// deep enough to stop the parse early is mostly made of.
pub fn check(html: &str, limits: Limits) -> Option<TooComplex> {
    let counts = Rc::new(Counts::default());
    let sink = Shape {
        limits,
        counts: counts.clone(),
        nodes: RefCell::default(),
        document: Node::new(None),
    };
    let mut parser = parse_fragment(
        sink,
        ParseOpts::default(),
        QualName::new(None, ns!(html), local_name!("div")),
        vec![],
        false,
    );
    let verdict = |counts: &Counts| {
        if counts.deepest.get() > limits.depth {
            Some(TooComplex::Deep {
                depth: counts.deepest.get(),
            })
        } else if counts.too_many(&limits) {
            Some(TooComplex::Large {
                elements: counts.elements.get(),
            })
        } else {
            None
        }
    };
    let mut rest = html;
    while !rest.is_empty() {
        let mut end = rest.len().min(CHUNK);
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        parser.process(StrTendril::from_slice(&rest[..end]));
        rest = &rest[end..];
        match verdict(&counts) {
            Some(TooComplex::Deep { depth }) => {
                let depth = depth.max(rough_depth(html));
                return Some(TooComplex::Deep { depth });
            }
            Some(large) => return Some(large),
            None => {}
        }
    }
    parser.finish();
    verdict(&counts)
}

/// Start tags less end tags, at their most, leaving out empty elements: only
/// to say how deep a document that is too deep is.
fn rough_depth(html: &str) -> usize {
    let (mut depth, mut deepest) = (0usize, 0usize);
    let bytes = html.as_bytes();
    for (i, _) in html.match_indices('<') {
        match bytes.get(i + 1) {
            Some(b'/') => depth = depth.saturating_sub(1),
            Some(c) if c.is_ascii_alphabetic() => {
                let name: String = html[i + 1..]
                    .chars()
                    .take_while(char::is_ascii_alphanumeric)
                    .map(|c| c.to_ascii_lowercase())
                    .collect();
                if !VOID.contains(&name.as_str()) {
                    depth += 1;
                    deepest = deepest.max(depth);
                }
            }
            _ => {}
        }
    }
    deepest
}

/// A node of the tree, reduced to its place in it. Every link is weak; the
/// sink owns the nodes, so a long row of siblings is not dropped recursively.
#[derive(Default)]
struct Node {
    /// Elements only.
    name: Option<QualName>,
    template: RefCell<Option<Handle>>,
    integration_point: Cell<bool>,
    parent: RefCell<Weak<Node>>,
    first: RefCell<Weak<Node>>,
    last: RefCell<Weak<Node>>,
    prev: RefCell<Weak<Node>>,
    next: RefCell<Weak<Node>>,
}

type Handle = Rc<Node>;

impl Node {
    fn new(name: Option<QualName>) -> Handle {
        Rc::new(Node {
            name,
            ..Node::default()
        })
    }
}

fn upgrade(link: &RefCell<Weak<Node>>) -> Option<Handle> {
    link.borrow().upgrade()
}

fn set(link: &RefCell<Weak<Node>>, to: Option<&Handle>) {
    *link.borrow_mut() = to.map(Rc::downgrade).unwrap_or_default();
}

/// Takes `node` out of its parent's children.
fn detach(node: &Handle) {
    let Some(parent) = upgrade(&node.parent) else {
        return;
    };
    let (prev, next) = (upgrade(&node.prev), upgrade(&node.next));
    match &prev {
        Some(prev) => set(&prev.next, next.as_ref()),
        None => set(&parent.first, next.as_ref()),
    }
    match &next {
        Some(next) => set(&next.prev, prev.as_ref()),
        None => set(&parent.last, prev.as_ref()),
    }
    set(&node.parent, None);
    set(&node.prev, None);
    set(&node.next, None);
}

fn append_child(parent: &Handle, child: &Handle) {
    detach(child);
    let last = upgrade(&parent.last);
    match &last {
        Some(last) => set(&last.next, Some(child)),
        None => set(&parent.first, Some(child)),
    }
    set(&child.prev, last.as_ref());
    set(&child.parent, Some(parent));
    set(&parent.last, Some(child));
}

fn insert_before(sibling: &Handle, child: &Handle) {
    let Some(parent) = upgrade(&sibling.parent) else {
        return;
    };
    detach(child);
    let prev = upgrade(&sibling.prev);
    match &prev {
        Some(prev) => set(&prev.next, Some(child)),
        None => set(&parent.first, Some(child)),
    }
    set(&child.prev, prev.as_ref());
    set(&child.next, Some(sibling));
    set(&child.parent, Some(&parent));
    set(&sibling.prev, Some(child));
}

/// Builds only the shape of the tree, and notes the deepest element.
struct Shape {
    limits: Limits,
    /// Every element made counts, copies the parser makes too.
    counts: Rc<Counts>,
    /// Owns every node.
    nodes: RefCell<Vec<Handle>>,
    document: Handle,
}

impl Shape {
    fn node(&self, name: Option<QualName>) -> Handle {
        let node = Node::new(name);
        self.nodes.borrow_mut().push(node.clone());
        node
    }

    /// Counts the elements from `node` up, but the fragment's own `html` root,
    /// and no further than one past the limit.
    fn note_depth(&self, node: &Handle) {
        // Already too many: the answer is known, and the rest of the piece
        // being parsed should cost as little as it can.
        if self.counts.too_many(&self.limits) {
            return;
        }
        let mut depth = 0;
        let mut at = Some(node.clone());
        while let Some(node) = at {
            if node.name.is_some() {
                depth += 1;
                if depth > self.limits.depth + 1 {
                    break;
                }
            }
            at = upgrade(&node.parent);
        }
        let depth = depth.saturating_sub(1);
        let counts = &self.counts;
        counts.depths.set(counts.depths.get().saturating_add(depth));
        if depth > counts.deepest.get() {
            counts.deepest.set(depth);
        }
    }

    fn insert(&self, child: NodeOrText<Handle>, place: impl FnOnce(&Handle)) {
        // Text adds no depth.
        if let NodeOrText::AppendNode(node) = child {
            place(&node);
            self.note_depth(&node);
        }
    }
}

impl TreeSink for Shape {
    type Handle = Handle;
    type Output = ();
    type ElemName<'a> = ExpandedName<'a>;

    fn finish(self) {}

    fn parse_error(&self, _msg: Cow<'static, str>) {}

    fn get_document(&self) -> Handle {
        self.document.clone()
    }

    fn elem_name<'a>(&'a self, target: &'a Handle) -> ExpandedName<'a> {
        // The tree builder asks only about elements.
        static NONE: std::sync::LazyLock<QualName> =
            std::sync::LazyLock::new(|| QualName::new(None, ns!(), local_name!("")));
        target.name.as_ref().unwrap_or(&NONE).expanded()
    }

    fn create_element(&self, name: QualName, attrs: Vec<Attribute>, flags: ElementFlags) -> Handle {
        let counts = &self.counts;
        counts.elements.set(counts.elements.get() + 1);
        // A copy the parser makes carries the attributes again.
        let bytes = attrs.iter().fold(0usize, |sum, attr| {
            let name = attr.name.prefix.as_ref().map_or(0, |p| p.len() + 1) + attr.name.local.len();
            sum.saturating_add(name).saturating_add(attr.value.len())
        });
        counts
            .attribute_bytes
            .set(counts.attribute_bytes.get().saturating_add(bytes));
        let node = self.node(Some(name));
        node.integration_point
            .set(flags.mathml_annotation_xml_integration_point);
        if flags.template {
            // The contents hang below the template, for the depth's sake.
            let contents = self.node(None);
            set(&contents.parent, Some(&node));
            *node.template.borrow_mut() = Some(contents);
        }
        node
    }

    fn create_comment(&self, _text: StrTendril) -> Handle {
        self.node(None)
    }

    fn create_pi(&self, _target: StrTendril, _data: StrTendril) -> Handle {
        self.node(None)
    }

    fn append(&self, parent: &Handle, child: NodeOrText<Handle>) {
        self.insert(child, |node| append_child(parent, node));
    }

    fn append_based_on_parent_node(
        &self,
        element: &Handle,
        prev_element: &Handle,
        child: NodeOrText<Handle>,
    ) {
        if upgrade(&element.parent).is_some() {
            self.append_before_sibling(element, child);
        } else {
            self.append(prev_element, child);
        }
    }

    fn append_doctype_to_document(&self, _: StrTendril, _: StrTendril, _: StrTendril) {}

    fn get_template_contents(&self, target: &Handle) -> Handle {
        target
            .template
            .borrow()
            .clone()
            .unwrap_or_else(|| target.clone())
    }

    fn same_node(&self, x: &Handle, y: &Handle) -> bool {
        Rc::ptr_eq(x, y)
    }

    fn set_quirks_mode(&self, _mode: QuirksMode) {}

    fn append_before_sibling(&self, sibling: &Handle, new_node: NodeOrText<Handle>) {
        self.insert(new_node, |node| insert_before(sibling, node));
    }

    fn add_attrs_if_missing(&self, _target: &Handle, _attrs: Vec<Attribute>) {}

    fn remove_from_parent(&self, target: &Handle) {
        detach(target);
    }

    fn reparent_children(&self, node: &Handle, new_parent: &Handle) {
        let mut children = Vec::new();
        let mut at = upgrade(&node.first);
        while let Some(child) = at {
            at = upgrade(&child.next);
            children.push(child);
        }
        for child in children {
            append_child(new_parent, &child);
            self.note_depth(&child);
        }
    }

    fn is_mathml_annotation_xml_integration_point(&self, handle: &Handle) -> bool {
        handle.integration_point.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn depth(html: &str) -> usize {
        too_deep(html, usize::MAX - 1).unwrap_or_else(|| {
            // Below the limit the depth is not reported; find it by bisecting.
            let (mut low, mut high) = (0, 100_000);
            while low < high {
                let mid = (low + high) / 2;
                if too_deep(html, mid).is_some() {
                    low = mid + 1;
                } else {
                    high = mid;
                }
            }
            low
        })
    }

    #[test]
    fn measures_the_depth_of_elements() {
        assert_eq!(depth(""), 0);
        assert_eq!(depth("text"), 0);
        assert_eq!(depth("<p>a</p><p>b</p>"), 1);
        assert_eq!(depth("<div><div><b>x</b></div></div>"), 3);
        assert_eq!(depth("<br><img src=x><hr>"), 1);
    }

    #[test]
    fn the_limit_itself_is_allowed() {
        let at = |n: usize| "<div>".repeat(n);
        assert_eq!(too_deep(&at(MAX_NESTING), MAX_NESTING), None);
        assert!(too_deep(&at(MAX_NESTING + 1), MAX_NESTING).is_some());
    }

    #[test]
    fn says_how_deep_a_deep_document_is() {
        let html = "<div>".repeat(200_000);
        assert_eq!(too_deep(&html, MAX_NESTING), Some(200_000));
    }

    // Closing tags that the parser reads as text or ignores do not make a
    // document look shallow.
    #[test]
    fn closing_tags_the_parser_does_not_honour_are_not_counted() {
        for unit in [
            "<div><!--</div>-->",
            "<div><span title=\"</div>\"></span>",
            "<div></span>",
            "<div><textarea></div></textarea>",
            "<div><style></div></style>",
            "<b><div></b>",
            "<span><div></span>",
            "<div>&lt;/div&gt;",
        ] {
            let html = unit.repeat(2_000);
            assert!(too_deep(&html, MAX_NESTING).is_some(), "{unit}");
        }
    }

    #[test]
    fn elements_the_parser_closes_itself_do_not_add_up() {
        for unit in [
            "<p>a",
            "<li>a",
            "<td>a",
            "<option>a",
            "<div>a</div>",
            "<br>",
        ] {
            let html = unit.repeat(20_000);
            assert_eq!(too_deep(&html, MAX_NESTING), None, "{unit}");
        }
    }

    #[test]
    fn a_megabyte_that_nests_deeply_is_found_quickly() {
        let mib = 1024 * 1024;
        for unit in [
            "<div>",
            "<details>",
            "<blockquote>\n",
            "<em>",
            "<span title=x>",
        ] {
            let html = unit.repeat(mib / unit.len());
            let start = Instant::now();
            assert!(too_deep(&html, MAX_NESTING).is_some(), "{unit}");
            let took = start.elapsed();
            // A debug build; the sanitizer took minutes on these.
            assert!(took < Duration::from_secs(20), "{unit}: {took:?}");
        }
    }

    /// `k` formatting elements, closed by their `</div>`, then `n` blocks of
    /// text before each of which the parser opens all `k` again.
    fn reopened(k: usize, n: usize) -> String {
        let mut html = String::from("<div>");
        for i in 0..k {
            html += &format!("<b id={i}>");
        }
        html + "</div>" + &"<div>x</div>".repeat(n)
    }

    #[test]
    fn formatting_elements_opened_again_and_again_are_too_many() {
        let html = reopened(490, 4_000);
        let start = Instant::now();
        let found = check(&html, Limits::for_html(&html));
        let took = start.elapsed();
        assert!(
            matches!(found, Some(TooComplex::Large { elements }) if elements > html.len()),
            "{found:?}"
        );
        // Not deep: the depth check alone let it through.
        assert_eq!(too_deep(&html, MAX_NESTING), None);
        // A debug build; it took ten seconds before it stopped early.
        assert!(took < Duration::from_secs(20), "{took:?}");
    }

    #[test]
    fn a_megabyte_opened_again_and_again_is_found_quickly() {
        let html = reopened(490, 1024 * 1024 / 12);
        let start = Instant::now();
        let found = check(&html, Limits::for_html(&html));
        let took = start.elapsed();
        assert!(matches!(found, Some(TooComplex::Large { .. })), "{found:?}");
        assert!(took < Duration::from_secs(20), "{took:?}");
    }

    // A few formatting elements left open, as people do, are fine.
    #[test]
    fn a_few_formatting_elements_opened_again_are_not_too_many() {
        let html = reopened(5, 20_000);
        assert_eq!(check(&html, Limits::for_html(&html)), None);
    }

    // What the parser adds itself stays below one element per byte.
    #[test]
    fn elements_the_parser_adds_are_not_too_many() {
        for unit in [
            "<td>",
            "</p>",
            "</br>",
            "<li>",
            "<table><tr>",
            "<table><col>",
            "<p>a",
            "<b><p>x</b>",
            "<a href=#>x",
            "<table><b>x",
        ] {
            let html = unit.repeat(20_000);
            let found = check(&html, Limits::for_html(&html));
            assert!(
                !matches!(found, Some(TooComplex::Large { .. })),
                "{unit}: {found:?}"
            );
        }
    }

    /// One `<b>` with an attribute `len` bytes long, closed by its `</div>`,
    /// then `n` blocks of text before each of which the parser opens it again.
    fn reopened_with(attribute: &str, len: usize, n: usize) -> String {
        format!("<div><b {attribute}=\"{}\"></div>", "A".repeat(len)) + &"<div>x</div>".repeat(n)
    }

    #[test]
    fn an_attribute_copied_again_and_again_is_too_much() {
        for (attribute, len, n) in [
            ("title", 50 * 1024, 4_166),
            ("class", 10 * 1024, 2_000),
            ("id", 1024, 1_000),
            ("lang", 1024, 1_000),
        ] {
            let html = reopened_with(attribute, len, n);
            let start = Instant::now();
            let found = check(&html, Limits::for_html(&html));
            let took = start.elapsed();
            // 1 KB once a thousand times is a megabyte, below the allowance.
            if len * n <= html.len() + max_attribute_bytes(0) {
                assert_eq!(found, None, "{attribute} {len}×{n}");
                continue;
            }
            assert!(
                matches!(found, Some(TooComplex::Large { .. })),
                "{attribute}: {found:?}"
            );
            // A debug build; the sanitizer made 208 MB of the first in 2.8 s.
            assert!(took < Duration::from_secs(20), "{attribute}: {took:?}");
        }
        // Several reopened, each with a shorter attribute, add up all the same.
        let mut html = String::from("<div>");
        for i in 0..8 {
            html += &format!("<b title=\"{i}{}\">", "A".repeat(4 * 1024));
        }
        html += &("</div>".to_string() + &"<div>x</div>".repeat(2_000));
        assert!(matches!(
            check(&html, Limits::for_html(&html)),
            Some(TooComplex::Large { .. })
        ));
    }

    // Long attributes the document writes itself, however many, are fine.
    #[test]
    fn long_attributes_written_out_are_not_too_much() {
        let unit = format!(
            "<p><a href=\"#{}\" title=\"{}\">x</a></p>",
            "h".repeat(2000),
            "t".repeat(2000)
        );
        let html = unit.repeat(500);
        assert_eq!(check(&html, Limits::for_html(&html)), None);
        // A table where every cell has a class and a style-like attribute.
        let row = format!(
            "<tr>{}</tr>",
            "<td class=\"num right\" title=\"value\">1</td>".repeat(30)
        );
        let html = format!("<table><tbody>{}</tbody></table>", row.repeat(5_000));
        assert_eq!(check(&html, Limits::for_html(&html)), None);
    }

    #[test]
    fn a_megabyte_of_ordinary_html_is_measured_quickly() {
        let unit = "<p>Some <b>bold</b> and <a href=\"#x\">a link</a>.</p>\n<ul><li>one</li><li>two</li></ul>\n";
        let html = unit.repeat(1024 * 1024 / unit.len());
        let start = Instant::now();
        assert_eq!(too_deep(&html, MAX_NESTING), None);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(20), "{took:?}");
    }
}
