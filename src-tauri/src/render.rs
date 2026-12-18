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

use crate::images::{BlockedImage, Image, Images};
use crate::limits::MAX_DIAGRAM_BYTES;
pub use crate::nesting::TooComplex;
use crate::nesting::{self, Limits};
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

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub enum DiagramKind {
    PlantUml,
    D2,
    Tikz,
    Pikchr,
}

#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
pub struct DiagramJob {
    /// `dg-{n}`, numbered in document order.
    pub id: String,
    pub kind: DiagramKind,
    pub source: String,
}

impl DiagramJob {
    /// Whether the source is too large to draw before the user asks for it.
    pub fn large(&self) -> bool {
        self.source.len() > MAX_DIAGRAM_BYTES
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Rendered {
    pub html: String,
    pub toc: Vec<TocEntry>,
    pub jobs: Vec<DiagramJob>,
    /// The image with URL `{image_url_base}{i}` is `images[i]`.
    pub images: Vec<Image>,
    pub frontend_diagrams: usize,
}

impl Rendered {
    /// The images not loaded until the user asks for them.
    pub fn blocked_images(&self) -> Vec<BlockedImage> {
        self.images
            .iter()
            .enumerate()
            .filter_map(|(index, image)| image.blocked(index))
            .collect()
    }
}

/// The document as a page, unless its HTML nests too deeply or makes too many
/// elements to sanitize in reasonable time (see [`crate::limits`]).
pub fn render(markdown: &str, ctx: &RenderCtx) -> Result<Rendered, TooComplex> {
    let options = options();
    let arena = Arena::new();
    let root = parse_document(&arena, markdown, &options);

    let mut jobs = Vec::new();
    let mut images = Images::default();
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
                    let source = block.literal.clone();
                    let job = DiagramJob { id, kind, source };
                    let html = placeholder(&lang, Some(&job), &block.literal);
                    jobs.push(job);
                    html
                } else {
                    highlight(Some(&lang), &block.literal)
                }),
                None => Some(highlight(None, &block.literal)),
            },
            NodeValue::Image(link) => {
                if let Some((path, bytes)) = local_image(&link.url, &ctx.doc_dir) {
                    let index = images.add(path, bytes);
                    link.url = format!("{}{index}", ctx.image_url_base);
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
    if let Some(too_complex) = nesting::check(&html, Limits::for_html(&html)) {
        return Err(too_complex);
    }

    // Raw HTML `<img>` tags are found while sanitizing, by the parser that
    // reads them, and resolved like Markdown images.
    let found = Arc::new(Mutex::new(images));
    let resolve = {
        let found = Arc::clone(&found);
        let doc_dir = ctx.doc_dir.clone();
        let base = ctx.image_url_base.clone();
        move |src: &str| {
            let (path, bytes) = local_image(src, &doc_dir)?;
            let mut images = found.lock().unwrap_or_else(PoisonError::into_inner);
            let index = images.add(path, bytes);
            Some(format!("{base}{index}"))
        }
    };
    let html = sanitize_html_resolving(&html, &ctx.image_url_base, resolve);
    let images = std::mem::take(&mut *found.lock().unwrap_or_else(PoisonError::into_inner));

    Ok(Rendered {
        html,
        toc,
        jobs,
        images: images.into_list(),
        frontend_diagrams,
    })
}

/// The document's text as it is, for one that cannot be rendered: no
/// Markdown, no HTML, no images and no diagrams.
pub fn render_plain(markdown: &str) -> Rendered {
    Rendered {
        html: format!(
            "<pre class=\"plain-source\">{}</pre>\n",
            escape_html(markdown)
        ),
        toc: Vec::new(),
        jobs: Vec::new(),
        images: Vec::new(),
        frontend_diagrams: 0,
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

/// `lang` must be one of the known diagram languages; it is not escaped. A
/// backend `job` too large to draw before the user asks says its size in
/// `data-large`; the frontend measures its own diagrams.
fn placeholder(lang: &str, job: Option<&DiagramJob>, source: &str) -> String {
    let id = job
        .map(|job| format!(r#" data-id="{}""#, job.id))
        .unwrap_or_default();
    let large = job
        .filter(|job| job.large())
        .map(|job| format!(r#" data-large="{}""#, job.source.len()))
        .unwrap_or_default();
    format!(
        r#"<div class="diagram" data-lang="{lang}"{id}{large} data-state="pending"><pre class="diagram-src">{}</pre></div>"#,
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

/// The file an image URL points to, if it is one that exists on this machine,
/// and its size.
fn local_image(url: &str, doc_dir: &Path) -> Option<(PathBuf, u64)> {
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
    let meta = std::fs::metadata(&path).ok()?;
    meta.is_file().then_some((path, meta.len()))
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

    fn render(markdown: &str, ctx: &RenderCtx) -> Rendered {
        super::render(markdown, ctx).expect("not too deep")
    }

    fn paths(r: &Rendered) -> Vec<&Path> {
        r.images.iter().map(|image| image.path.as_path()).collect()
    }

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
        assert!(paths(&r).iter().all(|p| p.is_absolute() && p.is_file()));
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
                paths(&r)[i],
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

    #[test]
    fn a_document_that_nests_too_deeply_is_not_rendered() {
        use crate::limits::MAX_NESTING;
        let deep = MAX_NESTING + 1;
        for markdown in [
            "<div>".repeat(deep),
            "<details>".repeat(deep),
            ">".repeat(deep) + " x\n",
            "> ".repeat(deep) + "x\n",
            "*".repeat(deep * 2) + "x" + &"*".repeat(deep * 2),
        ] {
            let result = super::render(&markdown, &ctx());
            let depth = match result {
                Err(TooComplex::Deep { depth }) => Some(depth),
                _ => None,
            };
            assert!(depth.is_some_and(|d| d > MAX_NESTING), "{markdown:.40}");
        }
        // The limit itself is fine.
        assert!(super::render(&"<div>".repeat(MAX_NESTING - 2), &ctx()).is_ok());
        assert!(super::render(&(">".repeat(MAX_NESTING - 2) + " x\n"), &ctx()).is_ok());
    }

    // Code shows tags as text; it does not hide the ones that are not.
    #[test]
    fn closing_tags_in_code_do_not_hide_deep_nesting() {
        let markdown = "a <span> `</span>`\n".repeat(600);
        assert!(super::render(&markdown, &ctx()).is_err());
        let markdown = "```\n".to_string() + &"<div>".repeat(600) + "\n```\n";
        assert!(super::render(&markdown, &ctx()).is_ok());
    }

    #[test]
    fn a_megabyte_that_nests_deeply_is_turned_down_quickly() {
        let mib = 1024 * 1024;
        for unit in ["<div>", "<details>", ">", "> "] {
            let markdown = unit.repeat(mib / unit.len()) + " x\n";
            let start = std::time::Instant::now();
            let result = super::render(&markdown, &ctx());
            let took = start.elapsed();
            assert!(result.is_err(), "{unit}");
            // A debug build on a shared CI runner (the release run once took 5.3 s);
            // the sanitizer took minutes on these.
            assert!(
                took < std::time::Duration::from_secs(20),
                "{unit}: {took:?}"
            );
        }
    }

    // Formatting elements closed by an outer end tag are opened again before
    // every text after it: a few kilobytes made the sanitizer tens of megabytes.
    #[test]
    fn formatting_elements_opened_again_and_again_are_not_rendered() {
        let mut markdown = String::from("<div>");
        for i in 0..490 {
            markdown += &format!("<b id={i}>");
        }
        markdown += "</div>";
        markdown += &"<div>x</div>".repeat(4_000);
        let start = std::time::Instant::now();
        let result = super::render(&(markdown + "\n"), &ctx());
        let took = start.elapsed();
        assert!(
            matches!(result, Err(TooComplex::Large { .. })),
            "{:?}",
            result.err()
        );
        // A debug build; it took 18 seconds to render.
        assert!(took < std::time::Duration::from_secs(20), "{took:?}");
    }

    // One formatting element with a long attribute, opened again before every
    // text: 100 KB made 208 MB of sanitized HTML.
    #[test]
    fn an_attribute_copied_again_and_again_is_not_rendered() {
        let markdown = format!("<div><b title=\"{}\"></div>", "A".repeat(50 * 1024))
            + &"<div>x</div>".repeat(4_166)
            + "\n";
        let start = std::time::Instant::now();
        let result = super::render(&markdown, &ctx());
        let took = start.elapsed();
        assert!(
            matches!(result, Err(TooComplex::Large { .. })),
            "{:?}",
            result.err()
        );
        assert!(took < std::time::Duration::from_secs(20), "{took:?}");
    }

    // A long document of tables and links, attributes and all, is rendered.
    #[test]
    fn a_large_document_of_tables_and_links_is_rendered() {
        let table = format!(
            "| {} |\n|{}\n{}\n",
            vec!["head"; 30].join(" | "),
            "---|".repeat(30),
            format!(
                "| {} |\n",
                vec!["[cell](https://example.com/a/long/path \"title\")"; 30].join(" | ")
            )
            .repeat(200),
        );
        let markdown = format!("# Data\n\n{table}\n").repeat(10);
        assert!(markdown.len() > 1024 * 1024);
        assert!(super::render(&markdown, &ctx()).is_ok());
    }

    // A document that nests deep, but no deeper than the limit, with plenty of
    // ordinary content down there, is still rendered.
    #[test]
    fn deep_ordinary_content_is_rendered() {
        let paragraphs = "Some words, *emphasis* and a [link](x).\n\n".repeat(5_000);
        let quoted: String = paragraphs
            .lines()
            .map(|line| "> ".repeat(100) + line + "\n")
            .collect();
        assert!(super::render(&quoted, &ctx()).is_ok());
        let list = "<ul><li>".repeat(150) + &"<p>a <b>b</b> c</p>\n".repeat(5_000);
        assert!(super::render(&list, &ctx()).is_ok());
    }

    #[test]
    fn the_samples_and_readme_are_not_too_deep() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        for file in ["README.md", "samples/showcase.md", "samples/second.md"] {
            let markdown = fs::read_to_string(root.join(file)).unwrap();
            let dir = root.join(file).parent().unwrap().to_path_buf();
            assert!(super::render(&markdown, &ctx_in(&dir)).is_ok(), "{file}");
        }
    }

    #[test]
    fn plain_text_is_the_source_escaped() {
        let r = render_plain("# <b>x</b> & ![](a.png)\n```mermaid\ny\n```");
        assert_eq!(
            r.html,
            "<pre class=\"plain-source\"># &lt;b&gt;x&lt;/b&gt; &amp; ![](a.png)\n```mermaid\ny\n```</pre>\n"
        );
        assert!(r.toc.is_empty() && r.jobs.is_empty() && r.images.is_empty());
        assert_eq!(r.frontend_diagrams, 0);
    }

    fn sparse(path: &Path, bytes: u64) {
        fs::File::create(path).unwrap().set_len(bytes).unwrap();
    }

    #[test]
    fn images_too_large_are_held_back_in_markdown_and_raw_html() {
        use crate::images::{Blocked, BlockedImage, Load};
        use crate::limits::MAX_IMAGE_BYTES;
        let dir = tempfile::tempdir().unwrap();
        sparse(&dir.path().join("big.png"), MAX_IMAGE_BYTES + 1);
        fs::write(dir.path().join("small.png"), b"s").unwrap();
        let r = render(
            "![](big.png) ![](small.png)\n\n<img src=\"big.png\" alt=\"b\">\n",
            &ctx_in(dir.path()),
        );
        let loads: Vec<Load> = r.images.iter().map(|i| i.load).collect();
        let held = Load::Blocked(Blocked::TooLarge);
        assert_eq!(loads, [held, Load::Yes, held]);
        // Still at their places in the page, for the frontend to swap.
        for i in 0..3 {
            assert!(r.html.contains(&format!("http://mdimg.localhost/{i}")));
        }
        assert_eq!(
            r.blocked_images(),
            [0, 2].map(|index| BlockedImage {
                index,
                bytes: MAX_IMAGE_BYTES + 1,
                dimensions: None,
                reason: Blocked::TooLarge
            })
        );
    }

    /// html5ever's serializer took the square of the length on a long text
    /// with many characters to escape: 1 MB of `&` took seconds (optimized),
    /// 10 MB minutes. Generous limits: a debug build on a shared CI runner.
    #[test]
    fn long_texts_full_of_escapes_render_in_linear_time() {
        use std::time::{Duration, Instant};
        let ctx = ctx();
        let timed = |what: &str, markdown: &str| {
            let start = Instant::now();
            let r = render(markdown, &ctx);
            let took = start.elapsed();
            assert!(took < Duration::from_secs(20), "{what}: {took:?}");
            r.html
        };
        // Each `&` costs the parser some microseconds in a debug build, which
        // is linear but slow (1 MB took 7 s here, 21 s on a CI runner): 10 MB
        // of it is left to serialize.rs's tests. The old serializer took about
        // 90 s on 256 KB of it.
        let cases = [
            ("©", "©", 10_000_000),
            ("°", "°", 10_000_000),
            ("&", "&amp;", 256 * 1024),
            ("& ", "&amp; ", 256 * 1024),
        ];
        for (unit, escaped, size) in cases {
            let count = size / unit.len();
            let text = unit.repeat(count);
            for (shape, markdown) in [
                ("paragraph", text.clone()),
                ("code block", format!("```\n{text}\n```\n")),
            ] {
                let html = timed(&format!("{unit:?} {shape} × {count}"), &markdown);
                // The paragraph loses its last space.
                let found = html.matches(escaped.trim_end()).count();
                assert_eq!(found, count, "{unit:?} {shape}");
            }
        }
        // An attribute value of raw HTML: 209 s for 2 MB in a debug build.
        let markdown = format!("<p title=\"{}\">x</p>\n", "&".repeat(2_000_000));
        let html = timed("attribute", &markdown);
        assert!(html.contains(&format!("<p title=\"{}\">x</p>", "&amp;".repeat(2_000_000))));
    }

    /// A PNG of the given dimensions: a valid header and nothing else, which is
    /// all that is read.
    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        png.extend(width.to_be_bytes());
        png.extend(height.to_be_bytes());
        png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
        png
    }

    #[test]
    fn images_too_many_pixels_are_held_back_in_markdown_and_raw_html() {
        use crate::images::{Blocked, BlockedImage, Dimensions, Load};
        let dir = tempfile::tempdir().unwrap();
        // 33 bytes that a webview would decode to 3.6 GB.
        fs::write(dir.path().join("bomb.png"), png(30_000, 30_000)).unwrap();
        fs::write(dir.path().join("photo.png"), png(4_000, 3_000)).unwrap();
        let r = render(
            "![](bomb.png) ![](photo.png)\n\n<img src=\"bomb.png\" alt=\"b\">\n",
            &ctx_in(dir.path()),
        );
        let loads: Vec<Load> = r.images.iter().map(|i| i.load).collect();
        let held = Load::Blocked(Blocked::TooManyPixels);
        assert_eq!(loads, [held, Load::Yes, held]);
        let dimensions = Some(Dimensions {
            width: 30_000,
            height: 30_000,
        });
        assert_eq!(
            r.blocked_images(),
            [0, 2].map(|index| BlockedImage {
                index,
                bytes: 33,
                dimensions,
                reason: Blocked::TooManyPixels
            })
        );
        let json = serde_json::to_string(&r.blocked_images()[0]).unwrap();
        assert_eq!(
            json,
            r#"{"index":0,"bytes":33,"dimensions":{"width":30000,"height":30000},"reason":"tooManyPixels"}"#
        );
    }

    /// Images whose size could not be read are held back; one file named a
    /// hundred times is read once, and only its start.
    #[test]
    fn a_hundred_references_to_a_slow_jpeg_render_quickly() {
        use crate::images::{Blocked, Load};
        use std::time::{Duration, Instant};
        let dir = tempfile::tempdir().unwrap();
        let mut jpeg = b"\xff\xd8".to_vec();
        jpeg.extend(b"\xff\xe0\0\x02".repeat(10 * 1024 * 1024));
        fs::write(dir.path().join("x.jpg"), &jpeg).unwrap();
        let markdown = "![](x.jpg)\n".repeat(50) + &"<img src=\"x.jpg\">\n".repeat(50);
        let start = Instant::now();
        let r = render(&markdown, &ctx_in(dir.path()));
        let took = start.elapsed();
        assert!(took < Duration::from_secs(20), "{took:?}");
        assert_eq!(r.images.len(), 100);
        let held = Load::Blocked(Blocked::UnknownSize);
        assert!(r.images.iter().all(|image| image.load == held));
    }

    #[test]
    fn pixels_of_repeated_references_count_towards_the_total() {
        use crate::images::{Blocked, Load};
        use crate::limits::MAX_IMAGES_TOTAL_PIXELS;
        let dir = tempfile::tempdir().unwrap();
        // 90 million pixels: each alone is within the limit.
        fs::write(dir.path().join("z.png"), png(10_000, 9_000)).unwrap();
        let markdown = "![](z.png)\n".repeat(4) + &"<img src=\"z.png\">\n".repeat(4);
        let r = render(&markdown, &ctx_in(dir.path()));
        let fits = (MAX_IMAGES_TOTAL_PIXELS / 90_000_000) as usize;
        assert_eq!(fits, 5);
        for (i, image) in r.images.iter().enumerate() {
            let expected = if i < fits {
                Load::Yes
            } else {
                Load::Blocked(Blocked::TotalTooManyPixels)
            };
            assert_eq!(image.load, expected, "image {i}");
        }
    }

    #[test]
    fn repeated_references_count_towards_the_total() {
        use crate::images::{Blocked, Load};
        use crate::limits::MAX_IMAGES_TOTAL_BYTES;
        let dir = tempfile::tempdir().unwrap();
        let each = 40 * 1024 * 1024;
        sparse(&dir.path().join("z.png"), each);
        let markdown = "![](z.png)\n".repeat(5) + &"<img src=\"z.png\">\n".repeat(5);
        let r = render(&markdown, &ctx_in(dir.path()));
        assert_eq!(r.images.len(), 10);
        let fits = (MAX_IMAGES_TOTAL_BYTES / each) as usize;
        for (i, image) in r.images.iter().enumerate() {
            let expected = if i < fits {
                Load::Yes
            } else {
                Load::Blocked(Blocked::TotalTooLarge)
            };
            assert_eq!(image.load, expected, "image {i}");
        }
    }

    #[test]
    fn a_large_backend_diagram_says_its_size_and_a_small_one_does_not() {
        use crate::limits::MAX_DIAGRAM_BYTES;
        let big = "a".repeat(MAX_DIAGRAM_BYTES + 1);
        let small = "a".repeat(MAX_DIAGRAM_BYTES - 1);
        let r = render(
            &format!("```d2\n{small}\n```\n\n```d2\n{big}\n```\n\n```mermaid\n{big}\n```\n"),
            &ctx(),
        );
        // The source ends with its newline.
        assert!(!r.jobs[0].large());
        let small_len = r.jobs[0].source.len();
        assert_eq!(small_len, MAX_DIAGRAM_BYTES);
        assert!(r.jobs[1].large());
        let attr = format!(r#"data-id="dg-1" data-large="{}""#, MAX_DIAGRAM_BYTES + 2);
        assert!(r.html.contains(&attr), "{attr}");
        assert_eq!(r.html.matches("data-large").count(), 1);
    }
}
