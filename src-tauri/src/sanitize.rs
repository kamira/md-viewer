//! HTML and SVG sanitizing: the only defense between a document and the webview.

use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::LazyLock;

use ammonia::{Builder, Url, UrlRelative};
use markup5ever::data::NAMED_ENTITIES;
use quick_xml::events::{BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer, XmlVersion, escape::partial_escape};

use crate::serialize::to_html;

/// Cleans `html`, dropping every `mdimg` URL in it.
pub fn sanitize_html(html: &str) -> String {
    static CLEANER: LazyLock<Builder<'static>> = LazyLock::new(|| cleaner(String::new(), |_| None));
    drop_other_inputs(&to_html(&CLEANER.clean(html)))
}

/// Cleans `html`, keeping only the `mdimg` URLs that start with `own`: the base
/// render gave this document's images. Any other, written by the document
/// itself, would name another tab's images.
pub fn sanitize_html_keeping(html: &str, own: &str) -> String {
    sanitize_html_resolving(html, own, |_| None)
}

/// As [`sanitize_html_keeping`], and gives each `<img src>` that is not an
/// `mdimg` URL to `resolve`: the URL it returns, which should start with `own`,
/// takes that source's place. A document's own raw HTML images are found so,
/// by the same parse that sanitizes them.
pub fn sanitize_html_resolving(
    html: &str,
    own: &str,
    resolve: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
) -> String {
    drop_other_inputs(&to_html(&cleaner(own.to_string(), resolve).clean(html)))
}

/// Whether `value`, once the webview resolves it against the page, is an image
/// URL of the `mdimg` protocol.
fn is_mdimg(value: &str) -> bool {
    static PAGE: LazyLock<Url> =
        LazyLock::new(|| Url::parse("http://tauri.localhost/").expect("a URL"));
    match PAGE.join(value) {
        Ok(url) => {
            url.scheme().eq_ignore_ascii_case("mdimg") || url.host_str() == Some("mdimg.localhost")
        }
        // Not a URL the webview could load either; checked as text all the same.
        Err(_) => value.to_ascii_lowercase().contains("mdimg"),
    }
}

/// Removes every `<input>` but checkboxes. ammonia cannot drop an element for
/// its attribute value, and an input that merely loses its type is a text field.
/// `html` is ammonia's output, where `<` outside a tag is always escaped and
/// attribute values are always in double quotes.
fn drop_other_inputs(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let (tag, after) = rest.split_at(tag_len(rest));
        if !tag.starts_with("<input") || tag.to_ascii_lowercase().contains(r#" type="checkbox""#) {
            out.push_str(tag);
        }
        rest = after;
    }
    out.push_str(rest);
    out
}

fn tag_len(tag: &str) -> usize {
    let mut quoted = false;
    for (i, byte) in tag.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b'>' if !quoted => return i + 1,
            _ => {}
        }
    }
    tag.len()
}

fn cleaner(
    own: String,
    resolve: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
) -> Builder<'static> {
    let mut builder = Builder::default();
    builder
        .add_tags(["details", "summary", "input", "section", "sup", "sub"])
        .add_generic_attributes(["class", "id"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("div", ["data-lang", "data-id", "data-state", "data-large"])
        .add_tag_attributes("span", ["data-math-style"])
        .add_tag_attributes("code", ["data-math-style"])
        // `data` is narrowed to images by the attribute filter.
        .url_schemes(HashSet::from(["http", "https", "mailto", "mdimg", "data"]))
        .url_relative(UrlRelative::PassThrough)
        .link_rel(None)
        .attribute_filter(move |element, attribute, value| {
            if element == "img"
                && attribute == "src"
                && !is_mdimg(value)
                && let Some(resolved) = resolve(value)
            {
                return Some(resolved.into());
            }
            let url = matches!(attribute, "href" | "src" | "cite");
            let allowed = !url
                || (data_url_is_allowed(element, attribute, value)
                    && (!is_mdimg(value) || (!own.is_empty() && value.starts_with(&own))));
            allowed.then_some(value.into())
        });
    builder
}

/// False for a `data:` URL anywhere but in an image's source.
fn data_url_is_allowed(element: &str, attribute: &str, value: &str) -> bool {
    // Parsed rather than prefix-matched: URL parsing ignores tabs, newlines
    // and leading spaces.
    match Url::parse(value) {
        Ok(url) if url.scheme() == "data" => {
            element == "img"
                && attribute == "src"
                && url.path().to_ascii_lowercase().starts_with("image/")
        }
        _ => true,
    }
}

/// The only elements kept; any other goes together with its content. An HTML
/// parser reading inline SVG acts on HTML names such as `p`, `img` or `iframe`.
const SVG_ELEMENTS: [&str; 61] = [
    "a",
    "animate",
    "animatemotion",
    "animatetransform",
    "circle",
    "clippath",
    "defs",
    "desc",
    "ellipse",
    "feblend",
    "fecolormatrix",
    "fecomponenttransfer",
    "fecomposite",
    "feconvolvematrix",
    "fediffuselighting",
    "fedisplacementmap",
    "fedistantlight",
    "fedropshadow",
    "feflood",
    "fefunca",
    "fefuncb",
    "fefuncg",
    "fefuncr",
    "fegaussianblur",
    "feimage",
    "femerge",
    "femergenode",
    "femorphology",
    "feoffset",
    "fepointlight",
    "fespecularlighting",
    "fespotlight",
    "fetile",
    "feturbulence",
    "filter",
    "g",
    "image",
    "line",
    "lineargradient",
    "marker",
    "mask",
    "metadata",
    "mpath",
    "path",
    "pattern",
    "polygon",
    "polyline",
    "radialgradient",
    "rect",
    "set",
    "stop",
    "style",
    "svg",
    "switch",
    "symbol",
    "text",
    "textpath",
    "title",
    "tspan",
    "use",
    "view",
];

/// Returns an empty string if `svg` is not well-formed XML or its root is not
/// one `<svg>` element.
///
/// Comments, processing instructions and the doctype are dropped, and CDATA
/// becomes escaped text, so that an HTML parser reads the result as XML does.
pub fn sanitize_svg(svg: &str) -> String {
    rewrite_svg(&numeric_entities(svg)).unwrap_or_default()
}

/// Rewrites HTML's named character references, which XML does not define (Pikchr
/// passes them through), as numeric ones. XML's own five and unknown names stay.
fn numeric_entities(svg: &str) -> Cow<'_, str> {
    let mut out = String::new();
    let mut copied = 0;
    for (start, _) in svg.match_indices('&') {
        let after = &svg[start + 1..];
        let len = after.bytes().take_while(u8::is_ascii_alphanumeric).count();
        let name = &after[..len];
        if !after[len..].starts_with(';') || matches!(name, "amp" | "lt" | "gt" | "quot" | "apos") {
            continue;
        }
        // Keyed with the `;`. The table also holds every prefix of a name, as 0.
        let Some(&(first, second)) = NAMED_ENTITIES.get(&after[..=len]) else {
            continue;
        };
        if first == 0 {
            continue;
        }
        out.push_str(&svg[copied..start]);
        for code in [first, second].into_iter().filter(|&c| c != 0) {
            out.push_str(&format!("&#x{code:x};"));
        }
        // The `&`, the name and the `;`.
        copied = start + len + 2;
    }
    if copied == 0 {
        return svg.into();
    }
    out.push_str(&svg[copied..]);
    out.into()
}

fn rewrite_svg(svg: &str) -> Option<String> {
    let mut reader = Reader::from_str(svg);
    let mut writer = Writer::new(Vec::new());
    let mut open = 0usize;
    // Depth inside a blocked element; nothing is written while it is not zero.
    let mut skipped = 0usize;
    let mut has_root = false;
    // The text of the `<style>` being read, filtered once it is complete: the
    // parser joins pieces that are apart in the source.
    let mut css: Option<String> = None;

    loop {
        let event = match reader.read_event().ok()? {
            Event::Eof => break,
            Event::Start(start) => {
                if open == 0 && !accept_root(&start, &mut has_root) {
                    return None;
                }
                open += 1;
                if skipped > 0 || css.is_some() || is_blocked(&start)? {
                    skipped += 1;
                    continue;
                }
                if local_name(start.name().0) == "style" {
                    css = Some(String::new());
                }
                Event::Start(clean_attributes(&start)?)
            }
            Event::Empty(start) => {
                if open == 0 && !accept_root(&start, &mut has_root) {
                    return None;
                }
                if skipped > 0 || css.is_some() || is_blocked(&start)? {
                    continue;
                }
                Event::Empty(clean_attributes(&start)?)
            }
            Event::End(end) => {
                open = open.checked_sub(1)?;
                if skipped > 0 {
                    skipped -= 1;
                    continue;
                }
                // Children of a `<style>` are skipped, so this closes it.
                if let Some(css) = css.take() {
                    let css = BytesText::from_escaped(partial_escape(clean_css(&css)));
                    writer.write_event(Event::Text(css)).ok()?;
                }
                Event::End(end)
            }
            _ if skipped > 0 => continue,
            Event::Text(text) => {
                let text = text.xml_content(XmlVersion::Implicit1_0);
                if open == 0 && !text.trim().is_empty() {
                    return None;
                }
                if let Some(css) = &mut css {
                    css.push_str(&text);
                    continue;
                }
                Event::Text(BytesText::from_escaped(partial_escape(text)))
            }
            Event::CData(data) => {
                if open == 0 {
                    return None;
                }
                let data = data.xml_content(XmlVersion::Implicit1_0);
                if let Some(css) = &mut css {
                    css.push_str(&data);
                    continue;
                }
                Event::Text(BytesText::from_escaped(partial_escape(data)))
            }
            Event::GeneralRef(reference) => {
                if open == 0 {
                    return None;
                }
                let character = match &*reference {
                    "amp" => '&',
                    "lt" => '<',
                    "gt" => '>',
                    "quot" => '"',
                    "apos" => '\'',
                    _ => reference.resolve_char_ref().ok()??,
                };
                if let Some(css) = &mut css {
                    css.push(character);
                    continue;
                }
                Event::GeneralRef(reference)
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => continue,
        };
        writer.write_event(event).ok()?;
    }

    if open != 0 || !has_root {
        return None;
    }
    String::from_utf8(writer.into_inner()).ok()
}

/// False for a second root element, or one that is not `<svg>`.
fn accept_root(start: &BytesStart, has_root: &mut bool) -> bool {
    !std::mem::replace(has_root, true) && local_name(start.name().0) == "svg"
}

/// The part after any namespace prefix, lowercased.
fn local_name(name: &str) -> String {
    name.rsplit(':').next().unwrap_or(name).to_ascii_lowercase()
}

/// HTML splits names at characters XML parsers may accept, such as `/`.
fn is_plain_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_alphanumeric() || "-_.:".contains(c))
}

/// `None` if an attribute cannot be parsed.
fn is_blocked(start: &BytesStart) -> Option<bool> {
    let name = start.name().0;
    let local = local_name(name);
    if !is_plain_name(name) || !SVG_ELEMENTS.contains(&local.as_str()) {
        return Some(true);
    }
    // An animation can write a link or a handler after sanitizing.
    if local == "set" || local.starts_with("animate") {
        for attribute in start.attributes() {
            let attribute = attribute.ok()?;
            if local_name(attribute.key.0) == "attributename" {
                let value = attribute.normalized_value(XmlVersion::Implicit1_0).ok()?;
                let target = local_name(value.trim());
                if target == "href" || target.starts_with("on") {
                    return Some(true);
                }
            }
        }
    }
    Some(false)
}

/// Drops event handlers and links that lead outside the SVG.
fn clean_attributes(start: &BytesStart) -> Option<BytesStart<'static>> {
    let mut clean = BytesStart::new(start.name().0.to_string());
    for attribute in start.attributes() {
        let attribute = attribute.ok()?;
        let key = attribute.key.0;
        let value = attribute.normalized_value(XmlVersion::Implicit1_0).ok()?;
        let local = local_name(key);
        let external_link =
            local == "href" && !(value.starts_with('#') || value.starts_with("data:image/"));
        if is_plain_name(key) && !local.starts_with("on") && !external_link {
            clean.push_attribute((key, &*value));
        }
    }
    Some(clean)
}

/// Removes `@import` rules and every `url()` that leads outside the document.
/// Names are compared with their escapes decoded, as a CSS parser reads them.
fn clean_css(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(first) = rest.chars().next() {
        let len = match first {
            '"' | '\'' => css_string(rest).1,
            '/' if rest.starts_with("/*") => comment_len(rest),
            // Its dashes would otherwise be read as part of the next name.
            '<' if rest.starts_with("<!--") => 4,
            '@' => {
                let (name, len) = css_name(&rest[1..]);
                if name.eq_ignore_ascii_case("import") {
                    rest = &rest[1 + len..];
                    rest = &rest[at_rule_len(rest)..];
                    // A space, so the text on both sides cannot join.
                    out.push(' ');
                    continue;
                }
                1 + len
            }
            _ => match css_name(rest) {
                (_, 0) => first.len_utf8(),
                (name, len) if name.eq_ignore_ascii_case("url") && rest[len..].starts_with('(') => {
                    let (target, arguments) = url_arguments(&rest[len + 1..]);
                    let target = target.trim().to_ascii_lowercase();
                    let end = len + 1 + arguments;
                    if !(target.starts_with('#') || target.starts_with("data:")) {
                        rest = &rest[end..];
                        out.push(' ');
                        continue;
                    }
                    end
                }
                (_, len) => len,
            },
        };
        out.push_str(&rest[..len]);
        rest = &rest[len..];
    }
    out
}

/// The character a backslash stands for, `None` for a line continuation, and
/// the length of the escape without its backslash.
fn css_escape(after: &str) -> (Option<char>, usize) {
    let digits = after
        .bytes()
        .take(6)
        .take_while(u8::is_ascii_hexdigit)
        .count();
    if digits > 0 {
        let code = u32::from_str_radix(&after[..digits], 16).unwrap_or_default();
        let character = char::from_u32(code).filter(|&c| c != '\0');
        // One white space ends the digits and belongs to the escape.
        let space = match &after.as_bytes()[digits..] {
            [b'\r', b'\n', ..] => 2,
            [b' ' | b'\t' | b'\r' | b'\n' | 0x0c, ..] => 1,
            _ => 0,
        };
        return (Some(character.unwrap_or('\u{fffd}')), digits + space);
    }
    match after.chars().next() {
        None => (None, 0),
        Some('\r') if after.starts_with("\r\n") => (None, 2),
        Some('\n' | '\r' | '\x0c') => (None, 1),
        Some(c) => (Some(c), c.len_utf8()),
    }
}

/// The identifier at the start of `css`, decoded, and its length.
fn css_name(css: &str) -> (String, usize) {
    let mut name = String::new();
    let mut len = 0;
    while let Some(c) = css[len..].chars().next() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii() {
            name.push(c);
            len += c.len_utf8();
        } else if c == '\\'
            && let (Some(escaped), used) = css_escape(&css[len + 1..])
        {
            name.push(escaped);
            len += 1 + used;
        } else {
            break;
        }
    }
    (name, len)
}

/// The quoted string at the start of `css`, decoded, and its length. An
/// unterminated string ends before the line break.
fn css_string(css: &str) -> (String, usize) {
    let quote = &css[..1];
    let mut text = String::new();
    let mut len = 1;
    while let Some(c) = css[len..].chars().next() {
        if css[len..].starts_with(quote) {
            return (text, len + 1);
        }
        match c {
            '\n' | '\r' | '\x0c' => break,
            '\\' => {
                let (escaped, used) = css_escape(&css[len + 1..]);
                text.extend(escaped);
                len += 1 + used;
            }
            _ => {
                text.push(c);
                len += c.len_utf8();
            }
        }
    }
    (text, len)
}

fn comment_len(css: &str) -> usize {
    css[2..].find("*/").map_or(css.len(), |end| end + 4)
}

/// The target of a `url(` and the length up to and including its `)`.
fn url_arguments(css: &str) -> (String, usize) {
    let start = css.len() - css.trim_ascii_start().len();
    let mut len = start;
    if css[len..].starts_with(['"', '\'']) {
        let (target, used) = css_string(&css[len..]);
        len += used;
        // Whatever follows the string, up to the closing parenthesis.
        while let Some(c) = css[len..].chars().next() {
            len += match c {
                ')' => return (target, len + 1),
                '"' | '\'' => css_string(&css[len..]).1,
                '/' if css[len..].starts_with("/*") => comment_len(&css[len..]),
                '\\' => 1 + css_escape(&css[len + 1..]).1,
                _ => c.len_utf8(),
            };
        }
        return (target, len);
    }
    let mut target = String::new();
    while let Some(c) = css[len..].chars().next() {
        match c {
            ')' => return (target, len + 1),
            '\\' => {
                let (escaped, used) = css_escape(&css[len + 1..]);
                target.extend(escaped);
                len += 1 + used;
            }
            _ => {
                target.push(c);
                len += c.len_utf8();
            }
        }
    }
    (target, len)
}

/// The length of the rest of an at-rule: up to its `;` or the end of its block.
fn at_rule_len(css: &str) -> usize {
    let mut depth = 0usize;
    let mut len = 0;
    while let Some(c) = css[len..].chars().next() {
        len += match c {
            '"' | '\'' => css_string(&css[len..]).1,
            '/' if css[len..].starts_with("/*") => comment_len(&css[len..]),
            '\\' => 1 + css_escape(&css[len + 1..]).1,
            ';' if depth == 0 => return len + 1,
            // It closes the block around the rule.
            '}' if depth == 0 => return len,
            '}' if depth == 1 => return len + 1,
            '(' | '[' | '{' => {
                depth += 1;
                1
            }
            ')' | ']' | '}' => {
                depth = depth.saturating_sub(1);
                1
            }
            _ => c.len_utf8(),
        };
    }
    len
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{RenderCtx, render};

    fn rendered(markdown: &str) -> String {
        let ctx = RenderCtx {
            doc_dir: std::env::temp_dir(),
            image_url_base: "http://mdimg.localhost/".to_string(),
        };
        render(markdown, &ctx).expect("not too deep").html
    }

    /// The linear serializer writes what html5ever's would, with this
    /// application's own cleaner, on the README and the samples.
    #[test]
    fn serializes_as_html5ever_does() {
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        let mut options = comrak::Options::default();
        options.render.r#unsafe = true;
        options.extension.table = true;
        options.extension.tasklist = true;
        options.extension.footnotes = true;
        for file in ["README.md", "samples/showcase.md", "samples/second.md"] {
            let markdown = std::fs::read_to_string(format!("{root}/{file}")).unwrap();
            let html = comrak::markdown_to_html(&markdown, &options);
            let document = cleaner("http://mdimg.localhost/".into(), |_| None).clean(&html);
            assert_eq!(to_html(&document), document.to_string(), "{file}");
        }
    }

    fn assert_without(out: &str, banned: &[&str]) {
        let lower = out.to_lowercase();
        for b in banned {
            assert!(!lower.contains(b), "{b} survived in {out}");
        }
    }

    fn assert_with(out: &str, wanted: &[&str]) {
        for w in wanted {
            assert!(out.contains(w), "{w} missing from {out}");
        }
    }

    #[test]
    fn strips_script_and_handlers() {
        let s = sanitize_html(
            r#"<p onclick="x()">a</p><script>x()</script><a href="javascript:x()">l</a>"#,
        );
        assert!(!s.contains("onclick"));
        assert!(!s.contains("<script"));
        assert!(!s.contains("javascript:"));
    }

    #[test]
    fn keeps_placeholders_math_details() {
        let s = sanitize_html(
            r#"<div class="diagram" data-lang="mermaid" data-id="dg-0" data-state="pending"></div><span data-math-style="inline">x</span><details><summary>s</summary></details>"#,
        );
        for k in [
            "data-lang=\"mermaid\"",
            "data-id=\"dg-0\"",
            "data-math-style",
            "<details>",
        ] {
            assert!(s.contains(k), "{k}");
        }
    }

    #[test]
    fn keeps_its_own_image_urls_and_relative_links() {
        let own = "http://mdimg.localhost/1/c0ffee/";
        let s = sanitize_html_keeping(
            r#"<img src="http://mdimg.localhost/1/c0ffee/0"><a href="other.md#x">o</a>"#,
            own,
        );
        assert!(s.contains("mdimg.localhost/1/c0ffee/0"), "{s}");
        assert!(s.contains("other.md#x"));
    }

    /// A document may name the image URLs of another tab, but it cannot have them loaded.
    #[test]
    fn drops_image_urls_the_document_wrote() {
        let own = "http://mdimg.localhost/2/c0ffee/";
        for url in [
            "http://mdimg.localhost/1/0",
            "http://mdimg.localhost/1/beef/0",
            "HTTP://MDIMG.LOCALHOST/1/0",
            "https://mdimg.localhost/1/0",
            "//mdimg.localhost/1/0",
            "\\\\mdimg.localhost/1/0",
            " http://mdimg.localhost/1/0",
            "http://mdimg.localhost:80/1/0",
            "mdimg://localhost/1/0",
            "MdImg:/localhost/1/0",
            // Its own base with the wrong scheme, or a lookalike of it.
            "https://mdimg.localhost/2/c0ffee/0",
            "http://mdimg.localhost/2/c0ffee",
        ] {
            let html = format!(r#"<img src="{url}"><a href="{url}">a</a><q cite="{url}">q</q>"#);
            for out in [sanitize_html(&html), sanitize_html_keeping(&html, own)] {
                assert!(!out.to_lowercase().contains("mdimg"), "{url}: {out}");
            }
        }
    }

    #[test]
    fn render_drops_mdimg_urls_of_the_text_and_keeps_its_own() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("pic.png"), b"x").unwrap();
        let ctx = RenderCtx {
            doc_dir: dir.path().to_path_buf(),
            image_url_base: "http://mdimg.localhost/2/c0ffee/".to_string(),
        };
        let out = render(
            "![a](http://mdimg.localhost/1/0)\n\n<img src=\"http://mdimg.localhost/1/0\">\n\n![b](pic.png)\n\n[c](mdimg://localhost/1/0)",
            &ctx,
        )
        .expect("not too deep")
        .html;
        assert_eq!(out.matches("mdimg").count(), 1, "{out}");
        assert!(
            out.contains(r#"src="http://mdimg.localhost/2/c0ffee/0""#),
            "{out}"
        );
    }

    #[test]
    fn strips_embedding_and_form_elements() {
        let s = sanitize_html(
            r#"<iframe src="https://e.com" srcdoc="<script>x()</script>"></iframe><style>body{display:none}</style><object data="x.swf"><embed src="x.swf"></object><form action="https://e.com"><button formaction="javascript:x()">go</button></form><meta http-equiv="refresh" content="0;url=https://e.com"><base href="https://e.com/"><link rel="stylesheet" href="x.css"><p style="position:fixed">ok</p>"#,
        );
        assert_without(
            &s,
            &[
                "<iframe",
                "<style",
                "display:none",
                "<object",
                "<embed",
                "<form",
                "<button",
                "<meta",
                "<base",
                "<link",
                "style=",
                "e.com",
                "javascript:",
            ],
        );
        assert_with(&s, &["<p>ok</p>"]);
    }

    #[test]
    fn strips_disguised_script_urls() {
        let s = sanitize_html(
            "<a href=\"JaVaScRiPt:x()\">a</a><a href=\"&#106;avascript:x()\">b</a><a href=\"java\tscript:x()\">c</a><a href=\" vbscript:x()\">d</a><a href=\"file:///c:/x\">e</a><img src=x onerror=x()>",
        );
        assert_without(&s, &["script:", "script\t", "file:", "onerror"]);
    }

    #[test]
    fn keeps_data_urls_only_for_images() {
        let s = sanitize_html(
            "<img src=\"data:image/png;base64,AA==\"><a href=\"data:text/html,<p>\">a</a><a href=\"da\nta:image/png,x\">b</a><img src=\"d&#9;ata:text/html,x\"><blockquote cite=\"data:image/png,y\">q</blockquote>",
        );
        assert_with(&s, &["data:image/png;base64,AA=="]);
        assert_eq!(s.matches("href=").count(), 0, "{s}");
        assert_without(&s, &["text/html", "cite="]);
    }

    #[test]
    fn keeps_text_attributes_that_look_like_data_urls() {
        let s = sanitize_html(r#"<img src="a.png" alt="data: overview" title="Data:1">"#);
        assert_with(&s, &[r#"alt="data: overview""#, r#"title="Data:1""#]);
    }

    #[test]
    fn keeps_task_checkbox_and_drops_other_input_attributes() {
        let s = sanitize_html(
            r#"<input type="checkbox" checked="" disabled="" name="n" value="v" src="x" autofocus>"#,
        );
        assert_with(&s, &[r#"<input type="checkbox" checked="" disabled="">"#]);
    }

    #[test]
    fn does_not_rewrite_link_rel() {
        let s = sanitize_html(r#"<a href="https://e.com">a</a>"#);
        assert_eq!(s, r#"<a href="https://e.com">a</a>"#);
    }

    #[test]
    fn render_output_is_sanitized_and_keeps_its_markup() {
        let html = rendered(
            "# Title\n\n<script>x()</script>\n\n<iframe src=\"https://e.com\"></iframe>\n\n<div onclick=\"x()\">d</div>\n\n[l](javascript:x())\n\n- [x] done\n\n|a|\n|:-:|\n|1|\n\n$a$\n\nt[^1]\n\n```rust\nfn a(){}\n```\n\n```d2\nx\n```\n\n[^1]: note",
        );
        assert_without(&html, &["<script", "<iframe", "onclick", "javascript:"]);
        assert_with(
            &html,
            &[
                r#"<h1 id="title">"#,
                r##"href="#title""##,
                r#"type="checkbox""#,
                r#"align="center""#,
                r#"data-math-style="inline""#,
                r#"<section class="footnotes""#,
                r##"href="#fn-1""##,
                r#"id="fnref-1""#,
                r#"class="hl-"#,
                r#"class="language-rust""#,
                r#"data-lang="d2" data-id="dg-0" data-state="pending""#,
                r#"<pre class="diagram-src">"#,
            ],
        );
    }

    #[test]
    fn svg_removes_script_foreign_object_and_external_href() {
        let s = sanitize_svg(
            r##"<svg><script>x()</script><foreignObject/><a href="https://e.com"><rect onload="x()"/></a><use href="#g"/></svg>"##,
        );
        assert!(!s.contains("script"));
        assert!(!s.contains("foreignObject"));
        assert!(!s.contains("e.com"));
        assert!(!s.contains("onload"));
        assert!(s.contains(r##"href="#g""##));
    }

    #[test]
    fn svg_keeps_drawing_content() {
        let s = sanitize_svg(
            r##"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><!-- made by dot --><svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 10 10"><style>.a > .b{fill:red}</style><text font-family="Times,serif">a&#45;&gt;b &amp; 中文</text><image xlink:href="data:image/png;base64,AA=="/><path d="M0 0L1 1" marker-end="url(#m)"/></svg>"##,
        );
        assert_with(
            &s,
            &[
                r#"viewBox="0 0 10 10""#,
                ".a &gt; .b{fill:red}",
                r#"font-family="Times,serif""#,
                "a&#45;&gt;b &amp; 中文",
                r#"xlink:href="data:image/png;base64,AA==""#,
                r##"marker-end="url(#m)""##,
                "</svg>",
            ],
        );
        assert_without(&s, &["<?xml", "<!doctype", "<!--"]);
    }

    #[test]
    fn svg_removes_skipped_subtrees_and_disguised_names() {
        let s = sanitize_svg(
            r#"<svg:svg><svg:script>a()</svg:script><SCRIPT>b()</SCRIPT><foreignObject><div><foreignObject/>c()</div></foreignObject><rect ONLOAD="d()" svg:onclick="e()"/><rect x/onfocus="f()"/><iframe srcdoc="g"/><meta http-equiv="refresh" content="0"/><text>kept</text></svg:svg>"#,
        );
        assert_without(
            &s,
            &[
                "script",
                "a()",
                "b()",
                "c()",
                "foreignobject",
                "<div",
                "onload",
                "onclick",
                "onfocus",
                "iframe",
                "meta",
            ],
        );
        assert_with(&s, &["<text>kept</text>", "</svg:svg>"]);
    }

    #[test]
    fn svg_removes_disguised_and_animated_hrefs() {
        let s = sanitize_svg(
            r##"<svg><a href="&#106;avascript:x()"/><a xl:href="javascript:x()"/><a HREF=" #a"/><a href="data:text/html,x"/><set attributeName="href" to="javascript:x()"/><animate attributeName="xlink:href" values="javascript:x()"></animate><set attributeName="onload" to="x()"/><animate attributeName="opacity" values="0;1"/></svg>"##,
        );
        assert_without(
            &s,
            &["javascript", "&#106;", "href=", "text/html", "onload"],
        );
        assert_with(&s, &[r#"<animate attributeName="opacity" values="0;1"/>"#]);
    }

    // The frontend may insert SVG with innerHTML, where the HTML parser does not
    // read CDATA, comments or processing instructions the way XML does.
    #[test]
    fn svg_leaves_no_markup_hidden_from_xml() {
        let s = sanitize_svg(
            r#"<svg><style><![CDATA[</style><img src=x onerror=x()>]]></style><?p ><img src=x onerror=y()> ?><!--><img src=x onerror=z()>--><text><![CDATA[<b>]]></text></svg>"#,
        );
        assert_without(&s, &["<img", "<![cdata", "<?", "<!--", "<b>"]);
        assert_with(&s, &["&lt;b&gt;"]);
    }

    #[test]
    fn svg_that_is_not_well_formed_yields_nothing() {
        for bad in [
            "<svg><g></svg>",
            "<svg>",
            "<svg><rect a=1/></svg>",
            r#"<svg><rect a="1" a="2"/></svg>"#,
            "<svg>a & b</svg>",
            "<svg><text",
            "<svg>&nosuchentity;</svg>",
            r#"<svg a="&nosuchentity;"/>"#,
        ] {
            assert_eq!(sanitize_svg(bad), "", "{bad}");
        }
    }

    #[test]
    fn drops_inputs_that_are_not_checkboxes() {
        let s = sanitize_html(
            r#"a<input>b<input type="text" class="a>b" id="<input type=checkbox>">c<input type="password" disabled>d<input type="image">e<input title=' type="checkbox"' type="radio">f"#,
        );
        assert_eq!(s, "abcdef");
    }

    #[test]
    fn keeps_checkboxes_among_other_inputs() {
        let s = sanitize_html(
            r#"<input type="text"><p><input type="CheckBox" class="c"> &lt;input&gt; 中文</p>"#,
        );
        assert_eq!(
            s,
            r#"<p><input type="CheckBox" class="c"> &lt;input&gt; 中文</p>"#
        );
    }

    #[test]
    fn svg_whose_root_is_not_svg_yields_nothing() {
        for bad in [
            "",
            "\n",
            "<!-- empty -->",
            "plain text",
            "<p>x</p>",
            "<html><svg/></html>",
            "<script/>",
            "<svg/><svg/>",
            "<svg></svg><p>x</p>",
            "x<svg/>",
            "<svg/>x",
            "&amp;<svg/>",
            "<![CDATA[x]]><svg/>",
        ] {
            assert_eq!(sanitize_svg(bad), "", "{bad:?}");
        }
        assert_eq!(sanitize_svg("\n<svg/>\n"), "\n<svg/>\n");
    }

    #[test]
    fn svg_drops_html_elements() {
        let s = sanitize_svg(
            r#"<svg><p>a</p><img src="x"/><g><div><rect id="in-div"/></div><IMG/><b>b</b></g><iframe/><font color="red">c</font><html:body>d</html:body><text>kept</text></svg>"#,
        );
        assert_eq!(s, "<svg><g></g><text>kept</text></svg>");
    }

    #[test]
    fn svg_keeps_the_elements_drawing_tools_emit() {
        let svg = r##"<svg><title>t</title><desc>d</desc><defs><marker id="m"><path/></marker><linearGradient><stop/></linearGradient><radialGradient/><clipPath><rect/></clipPath><mask/><pattern/><filter><feGaussianBlur/><feMerge><feMergeNode/></feMerge></filter><symbol id="s"/><font><glyph/></font></defs><metadata/><g><a href="#s"><circle/><ellipse/><line/><polygon/><polyline/></a><switch><image/></switch><use href="#s"/><text><tspan>a</tspan><textPath href="#m">b</textPath></text><svg/></g></svg>"##;
        let expected = svg.replace("<font><glyph/></font>", "");
        assert_eq!(sanitize_svg(svg), expected);
    }

    fn styled(css: &str) -> String {
        sanitize_svg(&format!("<svg><style><![CDATA[{css}]]></style></svg>"))
    }

    #[test]
    fn svg_style_loses_imports() {
        for css in [
            r#"@import "https://e.com/a.css";"#,
            r#"@IMPORT url(https://e.com/a.css) screen;"#,
            r#"@\69mport "https://e.com/a.css";"#,
            r#"@imp\ort'https://e.com/;}';"#,
            r##"@import url("#a");"##,
            r#"@import "e.com""#,
        ] {
            let s = styled(&format!("{css}.a{{fill:red}}"));
            assert_without(&s, &["import", "e.com", "mport"]);
        }
        let s = styled(r#"@import "a;b{}.css";.a{fill:red}"#);
        assert_eq!(s, "<svg><style> .a{fill:red}</style></svg>");
    }

    #[test]
    fn svg_style_loses_external_urls() {
        for css in [
            "a{fill:url(https://e.com/x)}",
            "a{fill:URL( 'https://e.com/x' )}",
            r#"a{fill:url("//e.com/x?)")}"#,
            r"a{fill:u\72l(https://e.com/x)}",
            r"a{fill:\75\72\6c(https://e.com/x)}",
            r"a{fill:url(\68ttps://e.com/x)}",
            "a{fill:url(e.com.png)}",
            "a{fill:url(https://e.com/x",
            "@font-face{src:url(https://e.com/f) format('woff')}",
        ] {
            let s = styled(css);
            assert_without(&s, &["e.com", "url(", "u\\72l", "\\75"]);
            assert!(s.contains("<style>"), "{s}");
        }
    }

    #[test]
    fn svg_style_keeps_local_urls_and_ordinary_css() {
        let css = r##"/* @import url(x) */.a::after{content:"@import url(x) \" é"}#m{marker-end:url(#m);fill:url( "#g" )}@font-face{font-family:f;src:url(data:font/woff2;base64,AA==)}@media print{.b{fill:red}}.中{x:1}"##;
        assert_eq!(styled(css), format!("<svg><style>{css}</style></svg>"));
    }

    // An XML parser joins these pieces, so the filter must see them joined.
    #[test]
    fn svg_style_is_filtered_as_the_parser_reads_it() {
        for svg in [
            "<svg><style>@imp<!---->ort 'e.com';</style></svg>",
            "<svg><style>a{fill:u&#114;l(e.com)}</style></svg>",
            "<svg><style>a{fill:ur<![CDATA[l(e.com)}]]></style></svg>",
            "<svg><style>a{fill:ur<g/>l(e.com)}</style></svg>",
            "<svg><style>a{fill:ur<g>zz</g>l(e.com)}</style></svg>",
            "<svg><svg:STYLE>a{fill:url(e.com)}</svg:STYLE></svg>",
        ] {
            let s = sanitize_svg(svg);
            assert_without(&s, &["e.com", "zz", "<g"]);
            assert!(s.to_lowercase().contains("style>"), "{s}");
        }
    }

    #[test]
    fn svg_named_html_entities_become_numeric() {
        let out = sanitize_svg(
            r#"<svg><text x="a&nbsp;b">&rarr;&nbsp;&frac12;&Alpha;&NotEqualTilde; &amp;&lt;&gt;</text></svg>"#,
        );
        assert_eq!(
            out,
            "<svg><text x=\"a\u{a0}b\">&#x2192;&#xa0;&#xbd;&#x391;&#x2242;&#x338; &amp;&lt;&gt;</text></svg>"
        );
    }

    #[test]
    fn svg_named_entities_cannot_smuggle_markup() {
        let out = sanitize_svg(r#"<svg><a href="javascript&colon;x()">&LT;script&GT;</a></svg>"#);
        assert_eq!(out, "<svg><a>&#x3c;script&#x3e;</a></svg>");
    }
}
