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

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use html5ever::interface::{ElementFlags, NodeOrText, QuirksMode, TreeSink};
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::{Attribute, ExpandedName, ParseOpts, QualName, local_name, ns, parse_fragment};

/// The HTML is fed to the parser in pieces this long, and the depth checked
/// between them.
const CHUNK: usize = 16 * 1024;

/// Elements that never have content: they count in the rough count.
const VOID: [&str; 14] = [
    "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source",
    "track", "wbr",
];

/// The depth of `html`, once it is found to be deeper than `limit`; `None`
/// while it is not. The depth given is the larger of where the parse stopped
/// and a rough count of the tags, which a document deep enough to stop the
/// parse early is mostly made of.
pub fn too_deep(html: &str, limit: usize) -> Option<usize> {
    let deepest = Rc::new(Cell::new(0));
    let sink = Shape {
        limit,
        deepest: deepest.clone(),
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
    let mut rest = html;
    while !rest.is_empty() {
        let mut end = rest.len().min(CHUNK);
        while !rest.is_char_boundary(end) {
            end += 1;
        }
        parser.process(StrTendril::from_slice(&rest[..end]));
        rest = &rest[end..];
        if deepest.get() > limit {
            return Some(deepest.get().max(rough_depth(html)));
        }
    }
    parser.finish();
    (deepest.get() > limit).then(|| deepest.get())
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
    limit: usize,
    deepest: Rc<Cell<usize>>,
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
        let mut depth = 0;
        let mut at = Some(node.clone());
        while let Some(node) = at {
            if node.name.is_some() {
                depth += 1;
                if depth > self.limit + 1 {
                    break;
                }
            }
            at = upgrade(&node.parent);
        }
        let depth = depth.saturating_sub(1);
        if depth > self.deepest.get() {
            self.deepest.set(depth);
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

    fn create_element(
        &self,
        name: QualName,
        _attrs: Vec<Attribute>,
        flags: ElementFlags,
    ) -> Handle {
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
    use crate::limits::MAX_NESTING;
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
            assert!(took < Duration::from_secs(3), "{unit}: {took:?}");
        }
    }

    #[test]
    fn a_megabyte_of_ordinary_html_is_measured_quickly() {
        let unit = "<p>Some <b>bold</b> and <a href=\"#x\">a link</a>.</p>\n<ul><li>one</li><li>two</li></ul>\n";
        let html = unit.repeat(1024 * 1024 / unit.len());
        let start = Instant::now();
        assert_eq!(too_deep(&html, MAX_NESTING), None);
        let took = start.elapsed();
        assert!(took < Duration::from_secs(5), "{took:?}");
    }
}
