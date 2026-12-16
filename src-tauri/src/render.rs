//! Markdown to sanitized HTML. Raw HTML in the document passes through comrak,
//! so `render` sanitizes its whole output.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use comrak::nodes::{Node, NodeHtmlBlock, NodeValue};
use comrak::{Anchorizer, Arena, Options, format_html, parse_document};
use percent_encoding::percent_decode_str;
use serde::Serialize;
use syntect::html::{ClassStyle, ClassedHTMLGenerator};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

use crate::sanitize::sanitize_html_resolving;

/// Fence languages the frontend draws. `math` is left to comrak.
const FRONTEND_LANGS: [&str; 6] = [
    "mermaid",
    "vega",
    "vega-lite",
    "wavedrom",
    "dot",
    "graphviz",
];

pub struct RenderCtx {
    pub doc_dir: PathBuf,
    /// `http://mdimg.localhost/` on Windows, `mdimg://localhost/` elsewhere.
    pub image_url_base: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct TocEntry {
    pub level: u8,
    pub text: String,
    pub id: String,
}

#[derive(Serialize, Clone, Debug)]
pub enum DiagramKind {
    PlantUml,
    D2,
    Tikz,
    Pikchr,
}

#[derive(Serialize, Clone, Debug)]
pub struct DiagramJob {
    /// `dg-{n}`, numbered in document order.
    pub id: String,
    pub kind: DiagramKind,
    pub source: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Rendered {
    pub html: String,
    pub toc: Vec<TocEntry>,
    pub jobs: Vec<DiagramJob>,
    /// The image with URL `{image_url_base}{i}` is `images[i]`.
    pub images: Vec<PathBuf>,
    pub frontend_diagrams: usize,
}

pub fn render(markdown: &str, ctx: &RenderCtx) -> Rendered {
    let options = options();
    let arena = Arena::new();
    let root = parse_document(&arena, markdown, &options);

    let mut jobs = Vec::new();
    let mut images = Vec::new();
    let mut frontend_diagrams = 0;

    for node in root.descendants() {
        let replacement = match &mut node.data_mut().value {
            NodeValue::CodeBlock(block) => match normalize_lang(&block.info) {
                // comrak renders math itself, but only for a lowercase tag.
                Some(lang) if lang == "math" => {
                    block.info = lang;
                    None
                }
                Some(lang) => Some(if FRONTEND_LANGS.contains(&lang.as_str()) {
                    frontend_diagrams += 1;
                    placeholder(&lang, None, &block.literal)
                } else if let Some(kind) = backend_kind(&lang) {
                    let id = format!("dg-{}", jobs.len());
                    let html = placeholder(&lang, Some(&id), &block.literal);
                    let source = block.literal.clone();
                    jobs.push(DiagramJob { id, kind, source });
                    html
                } else {
                    highlight(Some(&lang), &block.literal)
                }),
                None => Some(highlight(None, &block.literal)),
            },
            NodeValue::Image(link) => {
                if let Some(path) = local_image(&link.url, &ctx.doc_dir) {
                    link.url = format!("{}{}", ctx.image_url_base, images.len());
                    images.push(path);
                }
                None
            }
            _ => None,
        };
        if let Some(literal) = replacement {
            node.data_mut().value = NodeValue::HtmlBlock(NodeHtmlBlock::new(literal));
        }
    }

    let toc = table_of_contents(root);
    let mut html = String::new();
    // Formatting into a String cannot fail.
    let _ = format_html(root, &options, &mut html);

    // Raw HTML `<img>` tags are found while sanitizing, by the parser that
    // reads them, and resolved like Markdown images.
    let found = Arc::new(Mutex::new(images));
    let resolve = {
        let found = Arc::clone(&found);
        let doc_dir = ctx.doc_dir.clone();
        let base = ctx.image_url_base.clone();
        move |src: &str| {
            let path = local_image(src, &doc_dir)?;
            let mut images = found.lock().unwrap_or_else(PoisonError::into_inner);
            let url = format!("{base}{}", images.len());
            images.push(path);
            Some(url)
        }
    };
    let html = sanitize_html_resolving(&html, &ctx.image_url_base, resolve);
    let images = std::mem::take(&mut *found.lock().unwrap_or_else(PoisonError::into_inner));

    Rendered {
        html,
        toc,
        jobs,
        images,
        frontend_diagrams,
    }
}

/// The first word of a fence info string, lowercased.
pub fn normalize_lang(info: &str) -> Option<String> {
    info.split_whitespace().next().map(str::to_lowercase)
}

fn options() -> Options<'static> {
    let mut options = Options::default();
    let extension = &mut options.extension;
    extension.strikethrough = true;
    extension.table = true;
    extension.autolink = true;
    extension.tasklist = true;
    extension.footnotes = true;
    extension.math_dollars = true;
    extension.math_code = true;
    extension.header_id_prefix = Some(String::new());
    extension.front_matter_delimiter = Some("---".to_string());
    options.render.r#unsafe = true;
    options
}

fn backend_kind(lang: &str) -> Option<DiagramKind> {
    match lang {
        "plantuml" | "puml" => Some(DiagramKind::PlantUml),
        "d2" => Some(DiagramKind::D2),
        "tikz" => Some(DiagramKind::Tikz),
        "pikchr" => Some(DiagramKind::Pikchr),
        _ => None,
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    // Writing into a String cannot fail.
    let _ = comrak::html::escape(&mut out, text);
    out
}

/// `lang` must be one of the known diagram languages; it is not escaped.
fn placeholder(lang: &str, id: Option<&str>, source: &str) -> String {
    let id = id
        .map(|id| format!(r#" data-id="{id}""#))
        .unwrap_or_default();
    format!(
        r#"<div class="diagram" data-lang="{lang}"{id} data-state="pending"><pre class="diagram-src">{}</pre></div>"#,
        escape_html(source)
    ) + "\n"
}

fn highlight(lang: Option<&str>, code: &str) -> String {
    static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);

    let syntax = lang
        .and_then(|lang| SYNTAXES.find_syntax_by_token(lang))
        .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text());
    let mut generator = ClassedHTMLGenerator::new_with_class_style(
        syntax,
        &SYNTAXES,
        ClassStyle::SpacedPrefixed { prefix: "hl-" },
    );
    let highlighted = LinesWithEndings::from(code)
        .try_for_each(|line| generator.parse_html_for_line_which_includes_newline(line));
    let body = match highlighted {
        Ok(()) => generator.finalize(),
        Err(_) => escape_html(code),
    };
    let class = lang
        .map(|lang| format!(r#" class="language-{}""#, escape_html(lang)))
        .unwrap_or_default();
    format!("<pre><code{class}>{body}</code></pre>\n")
}

/// The file an image URL points to, if it is one that exists on this machine.
fn local_image(url: &str, doc_dir: &Path) -> Option<PathBuf> {
    let lower = url.to_ascii_lowercase();
    if ["http:", "https:", "data:"]
        .iter()
        .any(|scheme| lower.starts_with(scheme))
    {
        return None;
    }
    let decoded = percent_decode_str(url).decode_utf8().ok()?;
    // `//host/share` names a network path; merely checking whether it exists
    // makes Windows contact the host.
    let mut start = decoded.chars().take(2);
    if start.by_ref().filter(|c| matches!(c, '/' | '\\')).count() == 2 {
        return None;
    }
    let path = std::path::absolute(doc_dir.join(&*decoded)).ok()?;
    path.is_file().then_some(path)
}

fn table_of_contents<'a>(root: Node<'a>) -> Vec<TocEntry> {
    // comrak assigns heading ids while formatting and does not expose them, so
    // repeat its steps: footnote ids are taken first, then headings in order.
    let mut anchorizer = Anchorizer::new();
    // Only a footnote id that a heading could also produce matters; comrak
    // leaves others percent-encoded or punctuated.
    let mut reserve = |name: &str, id: String| {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_".contains(c);
        if name.chars().all(plain) {
            anchorizer.anchorize(&id);
        }
    };
    for node in root.descendants() {
        match &node.data().value {
            NodeValue::FootnoteDefinition(definition) => {
                let name = &definition.name;
                reserve(name, format!("fn-{name}"));
            }
            NodeValue::FootnoteReference(reference) => {
                let name = &reference.name;
                let number = match reference.ref_num {
                    0 | 1 => String::new(),
                    n => format!("-{n}"),
                };
                reserve(name, format!("fnref-{name}{number}"));
            }
            _ => {}
        }
    }

    root.descendants()
        .filter_map(|node| {
            let level = match &node.data().value {
                NodeValue::Heading(heading) => heading.level,
                _ => return None,
            };
            let text = node.collect_text();
            let id = anchorizer.anchorize(&text);
            Some(TocEntry { level, text, id })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;

    fn ctx_in(dir: &Path) -> RenderCtx {
        RenderCtx {
            doc_dir: dir.to_path_buf(),
            image_url_base: "http://mdimg.localhost/".to_string(),
        }
    }

    fn ctx() -> RenderCtx {
        ctx_in(&std::env::temp_dir())
    }

    #[test]
    fn renders_gfm_table_and_tasklist() {
        let r = render("|a|b|\n|-|-|\n|1|2|\n\n- [x] done", &ctx());
        assert!(r.html.contains("<table>"));
        assert!(r.html.contains("type=\"checkbox\""));
    }

    #[test]
    fn frontend_diagram_becomes_placeholder() {
        let r = render("```mermaid\ngraph TD; A-->B\n```", &ctx());
        assert!(r.html.contains(r#"data-lang="mermaid""#));
        assert!(r.html.contains("A--&gt;B"));
        assert_eq!(r.frontend_diagrams, 1);
        assert!(r.jobs.is_empty());
    }

    #[test]
    fn backend_diagram_creates_job() {
        let r = render("```plantuml\n@startuml\nA->B\n@enduml\n```", &ctx());
        assert_eq!(r.jobs.len(), 1);
        assert_eq!(r.jobs[0].id, "dg-0");
        assert!(matches!(r.jobs[0].kind, DiagramKind::PlantUml));
        assert_eq!(r.jobs[0].source, "@startuml\nA->B\n@enduml\n");
        assert!(r.html.contains(r#"data-id="dg-0""#));
        assert_eq!(r.frontend_diagrams, 0);
    }

    #[test]
    fn numbers_every_backend_kind_in_document_order() {
        let r = render(
            "```pikchr\na\n```\n\n> ```d2\n> b\n> ```\n\n- ```tikz\n  c\n  ```",
            &ctx(),
        );
        let ids: Vec<&str> = r.jobs.iter().map(|j| j.id.as_str()).collect();
        assert_eq!(ids, ["dg-0", "dg-1", "dg-2"]);
        assert!(matches!(r.jobs[0].kind, DiagramKind::Pikchr));
        assert!(matches!(r.jobs[1].kind, DiagramKind::D2));
        assert!(matches!(r.jobs[2].kind, DiagramKind::Tikz));
    }

    #[test]
    fn normalizes_fence_languages() {
        assert_eq!(
            normalize_lang("Mermaid {theme=dark}").as_deref(),
            Some("mermaid")
        );
        assert_eq!(normalize_lang("   "), None);
        for (src, lang) in [
            ("```graphviz\na\n```", "graphviz"),
            ("```dot\na\n```", "dot"),
        ] {
            assert!(
                render(src, &ctx())
                    .html
                    .contains(&format!(r#"data-lang="{lang}""#))
            );
        }
        let r = render("```puml\nx\n```", &ctx());
        assert!(matches!(r.jobs[0].kind, DiagramKind::PlantUml));
        let r = render("```rust\nfn a(){}\n```", &ctx());
        assert!(r.html.contains("hl-"));
        assert!(!r.html.contains("diagram"));
    }

    #[test]
    fn highlights_unknown_language_as_escaped_plain_code() {
        let r = render("```no\"such<lang\n<b>&\n```", &ctx());
        assert!(r.html.contains(r#"class="language-no&quot;such&lt;lang""#));
        assert!(r.html.contains("&lt;b&gt;&amp;"));
        assert!(!r.html.contains("<b>"));
    }

    #[test]
    fn escapes_script_in_diagram_source() {
        let r = render("```mermaid\n</pre><script>x()</script>\n```", &ctx());
        assert!(!r.html.contains("<script>"));
    }

    #[test]
    fn math_inline_and_block() {
        let r = render("$a+b$\n\n$$\nx^2\n$$\n\n```math\ny\n```", &ctx());
        assert_eq!(r.html.matches("data-math-style").count(), 3);
        assert_eq!(r.frontend_diagrams, 0);
        assert!(!r.html.contains("diagram"));
    }

    #[test]
    fn math_fence_language_is_case_insensitive() {
        let r = render("```Math {x}\ny\n```", &ctx());
        assert!(r.html.contains("data-math-style"));
    }

    #[test]
    fn toc_collects_headings_with_ids() {
        let r = render("# 系統架構\n## Data flow", &ctx());
        assert_eq!(r.toc.len(), 2);
        assert_eq!(r.toc[0].text, "系統架構");
        assert_eq!(r.toc[1].level, 2);
        assert_eq!(r.toc[1].id, "data-flow");
    }

    #[test]
    fn toc_ids_match_the_ids_in_the_html() {
        let md = "# A\n# A\n# fn 1\n## `code` and *em*\n\nx[^1]\n\n[^1]: note";
        let r = render(md, &ctx());
        assert_eq!(r.toc.len(), 4);
        for entry in &r.toc {
            let tag = format!(r#"<h{} id="{}""#, entry.level, entry.id);
            assert!(r.html.contains(&tag), "{tag} not in {}", r.html);
        }
    }

    // comrak keeps such footnote ids percent-encoded or punctuated, so they
    // never collide with a heading id.
    #[test]
    fn toc_ids_are_not_suffixed_for_unusual_footnote_names() {
        let md =
            "# fn 註\n# fn ab\n# fn n\n\nx[^註] y[^a.b] z[^N]\n\n[^註]: 1\n\n[^a.b]: 2\n\n[^N]: 3";
        let r = render(md, &ctx());
        for entry in &r.toc {
            let tag = format!(r#"<h{} id="{}""#, entry.level, entry.id);
            assert!(r.html.contains(&tag), "{tag} not in {}", r.html);
        }
    }

    #[test]
    fn front_matter_is_hidden() {
        let r = render("---\ntitle: x\n---\n# H", &ctx());
        assert!(!r.html.contains("title: x"));
    }

    #[test]
    fn resolves_images_with_spaces_cjk_and_percent_encoding() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("我的 文件");
        fs::create_dir_all(dir.join("img")).unwrap();
        fs::create_dir_all(root.path().join("資產")).unwrap();
        fs::write(dir.join("img/a b.png"), b"a").unwrap();
        fs::write(root.path().join("資產/圖.png"), b"b").unwrap();
        let r = render(
            "![](img/a%20b.png) ![](../資產/圖.png) ![](missing.png)",
            &ctx_in(&dir),
        );
        assert_eq!(r.images.len(), 2);
        assert!(r.images.iter().all(|p| p.is_absolute() && p.is_file()));
        assert!(r.html.contains("http://mdimg.localhost/0"));
        assert!(r.html.contains("http://mdimg.localhost/1"));
        assert!(r.html.contains("missing.png"));
    }

    #[test]
    fn leaves_web_and_data_images_unchanged() {
        let r = render(
            "![](https://example.com/a.png) ![](data:image/png;base64,AA==)",
            &ctx(),
        );
        assert!(r.images.is_empty());
        assert!(r.html.contains("https://example.com/a.png"));
        assert!(r.html.contains("data:image/png;base64,AA=="));
    }

    #[test]
    fn resolves_local_images_in_raw_html_blocks_and_inline() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("icons")).unwrap();
        fs::write(dir.path().join("icons/128x128.png"), b"a").unwrap();
        fs::write(dir.path().join("b c.png"), b"b").unwrap();
        fs::write(dir.path().join("md.png"), b"c").unwrap();
        let r = render(
            "<p align=\"center\"><img src=\"icons/128x128.png\" width=\"96\" alt=\"icon\"></p>\n\n\
             ![md](md.png) and <img src=\"b%20c.png\"> inline\n",
            &ctx_in(dir.path()),
        );
        assert_eq!(r.images.len(), 3, "{}", r.html);
        for (i, name) in ["md.png", "icons/128x128.png", "b c.png"]
            .iter()
            .enumerate()
        {
            let url = format!(r#"src="http://mdimg.localhost/{i}""#);
            assert!(r.html.contains(&url), "{url} not in {}", r.html);
            assert_eq!(
                r.images[i],
                std::path::absolute(dir.path().join(name)).unwrap()
            );
        }
        assert!(!r.html.contains("128x128.png"), "{}", r.html);
        assert!(r.html.contains(r#"width="96""#));
    }

    #[test]
    fn leaves_web_data_and_missing_raw_html_images_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let r = render(
            "<img src=\"https://example.com/a.png\">\n\n\
             <img src=\"data:image/png;base64,AA==\">\n\n\
             text <img src=\"missing.png\">\n",
            &ctx_in(dir.path()),
        );
        assert!(r.images.is_empty(), "{}", r.html);
        assert!(r.html.contains(r#"src="https://example.com/a.png""#));
        assert!(r.html.contains(r#"src="data:image/png;base64,AA==""#));
        assert!(r.html.contains(r#"src="missing.png""#));
    }

    #[test]
    fn strips_mdimg_urls_written_in_raw_html() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("pic.png"), b"x").unwrap();
        let ctx = RenderCtx {
            doc_dir: dir.path().to_path_buf(),
            image_url_base: "http://mdimg.localhost/2/c0ffee/".to_string(),
        };
        let r = render(
            "<img src=\"http://mdimg.localhost/1/beef/0\">\n\n\
             <img src=\"mdimg://localhost/1/0\"> <img src=\"pic.png\">\n",
            &ctx,
        );
        assert_eq!(r.images.len(), 1);
        assert_eq!(r.html.matches("mdimg").count(), 1, "{}", r.html);
        assert!(
            r.html
                .contains(r#"src="http://mdimg.localhost/2/c0ffee/0""#)
        );
    }

    // Touching a `//host/share` path makes Windows contact that host, so such
    // image URLs are never looked up. A `//?/` path to a real file stands in.
    #[cfg(windows)]
    #[test]
    fn never_looks_up_unc_image_paths() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.png");
        fs::write(&file, b"a").unwrap();
        let path = file.to_str().unwrap().replace('\\', "/");
        for prefix in ["//%3F/", "%5C%5C%3F%5C", "//?/", "\\\\?\\"] {
            for md in [
                format!("![]({prefix}{path})"),
                format!("<img src=\"{prefix}{path}\">"),
            ] {
                let r = render(&md, &ctx_in(dir.path()));
                assert!(r.images.is_empty(), "{md} was looked up: {}", r.html);
            }
        }
    }
}
