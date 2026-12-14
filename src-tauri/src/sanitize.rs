//! HTML and SVG sanitizing: the only defense between a document and the webview.

use std::collections::HashSet;
use std::sync::LazyLock;

use ammonia::{Builder, Url, UrlRelative};
use quick_xml::events::{BytesStart, BytesText, Event};
use quick_xml::{Reader, Writer, XmlVersion, escape::partial_escape};

pub fn sanitize_html(html: &str) -> String {
    static CLEANER: LazyLock<Builder<'static>> = LazyLock::new(cleaner);
    CLEANER.clean(html).to_string()
}

fn cleaner() -> Builder<'static> {
    let mut builder = Builder::default();
    builder
        .add_tags(["details", "summary", "input", "section", "sup", "sub"])
        .add_generic_attributes(["class", "id"])
        .add_tag_attributes("input", ["type", "checked", "disabled"])
        .add_tag_attributes("div", ["data-lang", "data-id", "data-state"])
        .add_tag_attributes("span", ["data-math-style"])
        .add_tag_attributes("code", ["data-math-style"])
        // `data` is narrowed to images by the attribute filter.
        .url_schemes(HashSet::from(["http", "https", "mailto", "mdimg", "data"]))
        .url_relative(UrlRelative::PassThrough)
        .link_rel(None)
        .attribute_filter(|element, attribute, value| {
            let allowed = !matches!(attribute, "href" | "src" | "cite")
                || data_url_is_allowed(element, attribute, value);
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

/// Elements dropped together with their content. The HTML-only ones are here
/// because an HTML parser reading inline SVG would act on them.
const SVG_BLOCKED_ELEMENTS: [&str; 9] = [
    "script",
    "foreignobject",
    "iframe",
    "object",
    "embed",
    "form",
    "meta",
    "link",
    "base",
];

/// Returns an empty string if `svg` is not well-formed XML.
///
/// Comments, processing instructions and the doctype are dropped, and CDATA
/// becomes escaped text, so that an HTML parser reads the result as XML does.
pub fn sanitize_svg(svg: &str) -> String {
    rewrite_svg(svg).unwrap_or_default()
}

fn rewrite_svg(svg: &str) -> Option<String> {
    let mut reader = Reader::from_str(svg);
    let mut writer = Writer::new(Vec::new());
    let mut open = 0usize;
    // Depth inside a blocked element; nothing is written while it is not zero.
    let mut skipped = 0usize;

    loop {
        let event = match reader.read_event().ok()? {
            Event::Eof => break,
            Event::Start(start) => {
                open += 1;
                if skipped > 0 || is_blocked(&start)? {
                    skipped += 1;
                    continue;
                }
                Event::Start(clean_attributes(&start)?)
            }
            Event::Empty(start) => {
                if skipped > 0 || is_blocked(&start)? {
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
                Event::End(end)
            }
            _ if skipped > 0 => continue,
            Event::Text(text) => {
                let text = text.xml_content(XmlVersion::Implicit1_0);
                Event::Text(BytesText::from_escaped(partial_escape(text)))
            }
            Event::CData(data) => {
                let data = data.xml_content(XmlVersion::Implicit1_0);
                Event::Text(BytesText::from_escaped(partial_escape(data)))
            }
            Event::GeneralRef(reference) => {
                let predefined = matches!(&*reference, "amp" | "lt" | "gt" | "quot" | "apos");
                if !predefined && reference.resolve_char_ref().ok()?.is_none() {
                    return None;
                }
                Event::GeneralRef(reference)
            }
            Event::Comment(_) | Event::Decl(_) | Event::PI(_) | Event::DocType(_) => continue,
        };
        writer.write_event(event).ok()?;
    }

    if open != 0 {
        return None;
    }
    String::from_utf8(writer.into_inner()).ok()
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
    if !is_plain_name(name) || SVG_BLOCKED_ELEMENTS.contains(&local.as_str()) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::{RenderCtx, render};

    fn rendered(markdown: &str) -> String {
        let ctx = RenderCtx {
            doc_dir: std::env::temp_dir(),
            image_url_base: "http://mdimg.localhost/".to_string(),
        };
        render(markdown, &ctx).html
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
    fn keeps_mdimg_and_relative_links() {
        let s = sanitize_html(r#"<img src="http://mdimg.localhost/0"><a href="other.md#x">o</a>"#);
        assert!(s.contains("mdimg.localhost/0"));
        assert!(s.contains("other.md#x"));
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
            "<svg>&nbsp;</svg>",
            r#"<svg a="&nbsp;"/>"#,
        ] {
            assert_eq!(sanitize_svg(bad), "", "{bad}");
        }
    }
}
