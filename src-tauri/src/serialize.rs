//! Writes ammonia's cleaned tree back to HTML in linear time.
//!
//! html5ever's own serializer (0.40), which `Document::to_string` uses, looks
//! ahead to the next `<`, `>` (and `"` in an attribute) at every `&` or no-break
//! space it escapes. A long text or attribute value with many `&` and none of
//! those costs the count of `&` times the length: a 1 MB paragraph of `&` took
//! seconds, 10 MB minutes. This serializer writes the same output as html5ever's
//! (the tests compare the two), with an escape that reads each byte once.
//!
//! The rest follows html5ever's `HtmlSerializer` (MIT or Apache-2.0, The
//! html5ever Project Developers).
//!
//! ammonia hands out its tree only under `--cfg ammonia_unstable`, which
//! `.cargo/config.toml` at the repository root sets for rustc and rustdoc.

#[cfg(not(ammonia_unstable))]
compile_error!(
    "md-viewer needs `--cfg ammonia_unstable`, which .cargo/config.toml at the repository root \
     sets in build.rustflags and build.rustdocflags; a RUSTFLAGS or RUSTDOCFLAGS environment \
     variable replaces those, so add the flag there too"
);

use std::io;

use ammonia::Document;
use ammonia::rcdom::SerializableHandle;
use markup5ever::serialize::{AttrRef, Serialize, Serializer, TraversalScope};
use markup5ever::{LocalName, QualName, local_name, ns};

/// `document` as HTML: what `document.to_string()` gives, in linear time.
pub fn to_html(document: &Document) -> String {
    let handle: SerializableHandle = document.to_dom_node().into();
    let mut out = HtmlWriter::default();
    handle
        .serialize(&mut out, TraversalScope::ChildrenOnly(None))
        .expect("writing to memory does not fail");
    String::from_utf8(out.buf).expect("the escapes keep the text UTF-8")
}

struct Open {
    html_name: Option<LocalName>,
    ignore_children: bool,
}

struct HtmlWriter {
    buf: Vec<u8>,
    stack: Vec<Open>,
}

impl Default for HtmlWriter {
    fn default() -> Self {
        HtmlWriter {
            buf: Vec::new(),
            stack: vec![Open {
                html_name: None,
                ignore_children: false,
            }],
        }
    }
}

impl HtmlWriter {
    fn parent(&self) -> &Open {
        self.stack.last().expect("an element is open")
    }

    /// Escapes `&`, the no-break space, `<`, `>` and, in an attribute, `"`,
    /// as html5ever does, reading each byte once.
    fn write_escaped(&mut self, text: &str, attr_mode: bool) {
        let bytes = text.as_bytes();
        let mut written = 0;
        let mut i = 0;
        while i < bytes.len() {
            let (replacement, len): (&[u8], usize) = match bytes[i] {
                b'&' => (b"&amp;", 1),
                b'"' if attr_mode => (b"&quot;", 1),
                b'<' => (b"&lt;", 1),
                b'>' => (b"&gt;", 1),
                0xC2 if bytes.get(i + 1) == Some(&0xA0) => (b"&nbsp;", 2),
                _ => {
                    i += 1;
                    continue;
                }
            };
            self.buf.extend_from_slice(&bytes[written..i]);
            self.buf.extend_from_slice(replacement);
            i += len;
            written = i;
        }
        self.buf.extend_from_slice(&bytes[written..]);
    }
}

fn tag_name(name: &QualName) -> &LocalName {
    &name.local
}

impl Serializer for HtmlWriter {
    fn start_elem<'a, AttrIter>(&mut self, name: QualName, attrs: AttrIter) -> io::Result<()>
    where
        AttrIter: Iterator<Item = AttrRef<'a>>,
    {
        let html_name = (name.ns == ns!(html)).then(|| name.local.clone());
        if self.parent().ignore_children {
            self.stack.push(Open {
                html_name,
                ignore_children: true,
            });
            return Ok(());
        }

        self.buf.push(b'<');
        self.buf.extend_from_slice(tag_name(&name).as_bytes());
        for (name, value) in attrs {
            self.buf.push(b' ');
            match name.ns {
                ns!() => {}
                ns!(xml) => self.buf.extend_from_slice(b"xml:"),
                ns!(xmlns) => {
                    if name.local != local_name!("xmlns") {
                        self.buf.extend_from_slice(b"xmlns:");
                    }
                }
                ns!(xlink) => self.buf.extend_from_slice(b"xlink:"),
                _ => self.buf.extend_from_slice(b"unknown_namespace:"),
            }
            self.buf.extend_from_slice(name.local.as_bytes());
            self.buf.extend_from_slice(b"=\"");
            self.write_escaped(value, true);
            self.buf.push(b'"');
        }
        self.buf.push(b'>');

        let ignore_children = name.ns == ns!(html)
            && matches!(
                name.local,
                local_name!("area")
                    | local_name!("base")
                    | local_name!("basefont")
                    | local_name!("bgsound")
                    | local_name!("br")
                    | local_name!("col")
                    | local_name!("embed")
                    | local_name!("frame")
                    | local_name!("hr")
                    | local_name!("img")
                    | local_name!("input")
                    | local_name!("keygen")
                    | local_name!("link")
                    | local_name!("meta")
                    | local_name!("param")
                    | local_name!("source")
                    | local_name!("track")
                    | local_name!("wbr")
            );
        self.stack.push(Open {
            html_name,
            ignore_children,
        });
        Ok(())
    }

    fn end_elem(&mut self, name: QualName) -> io::Result<()> {
        let open = self.stack.pop().expect("an element is open");
        if !open.ignore_children {
            self.buf.extend_from_slice(b"</");
            self.buf.extend_from_slice(tag_name(&name).as_bytes());
            self.buf.push(b'>');
        }
        Ok(())
    }

    fn write_text(&mut self, text: &str) -> io::Result<()> {
        // html5ever's default options: scripting on, so `noscript` holds raw text.
        let raw = matches!(
            self.parent().html_name,
            Some(
                local_name!("style")
                    | local_name!("script")
                    | local_name!("xmp")
                    | local_name!("iframe")
                    | local_name!("noembed")
                    | local_name!("noframes")
                    | local_name!("plaintext")
                    | local_name!("noscript")
            )
        );
        if raw {
            self.buf.extend_from_slice(text.as_bytes());
        } else {
            self.write_escaped(text, false);
        }
        Ok(())
    }

    fn write_comment(&mut self, text: &str) -> io::Result<()> {
        self.buf.extend_from_slice(b"<!--");
        self.buf.extend_from_slice(text.as_bytes());
        self.buf.extend_from_slice(b"-->");
        Ok(())
    }

    fn write_doctype(&mut self, name: &str) -> io::Result<()> {
        self.buf.extend_from_slice(b"<!DOCTYPE ");
        self.buf.extend_from_slice(name.as_bytes());
        self.buf.push(b'>');
        Ok(())
    }

    fn write_processing_instruction(&mut self, target: &str, data: &str) -> io::Result<()> {
        self.buf.extend_from_slice(b"<?");
        self.buf.extend_from_slice(target.as_bytes());
        self.buf.push(b' ');
        self.buf.extend_from_slice(data.as_bytes());
        self.buf.push(b'>');
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use ammonia::Builder;

    use super::*;

    /// Both serializers on the same cleaned tree.
    fn both(builder: &Builder, html: &str) -> (String, String) {
        let document = builder.clean(html);
        (to_html(&document), document.to_string())
    }

    #[test]
    fn writes_what_html5ever_writes() {
        let mut keep_all = Builder::default();
        keep_all
            .add_tags(["svg", "math", "pre", "textarea", "noscript", "xmp", "title"])
            .add_generic_attributes(["title", "data-x", "xml:lang", "xmlns", "xlink:href"])
            .rm_clean_content_tags(["script", "style"])
            .add_tags(["style"])
            .strip_comments(false)
            .link_rel(None);
        let cases = [
            "",
            "plain",
            "a & b &amp; c &lt; d &gt; e \u{a0} f \"q\" 'a'",
            "<p title=\"a &amp; &quot;b&quot; <c> \u{a0}\">x</p>",
            "&\u{a0}\u{a0}&&\u{c2}\u{b0}\u{a9}\u{b7}\u{ab}&",
            "°©·« and \u{c2}",
            "<br><hr><img src=\"a.png\" alt=\"&<>\"><input type=checkbox><wbr>x",
            "<pre>\nfirst\n</pre><pre>\n\nsecond</pre><textarea>\n<b>&</b></textarea>",
            "<style>a > b { content: \"&\" }</style><noscript><b>&amp;</b></noscript>",
            "<xmp><b>&</b></xmp><title>a &amp; b</title>",
            "<!-- a comment & <b> -->text",
            "<svg><title>t&amp;</title><a xlink:href=\"#x\">l</a></svg>",
            "<math><mi>x</mi></math>",
            "<table><tr><td>1 & 2</td></tr></table><ul><li>a<li>b</ul>",
            "<div><b><i>nested &amp; open",
            "中文、日本語、😀 & <b>粗</b>",
        ];
        for builder in [&Builder::default(), &keep_all] {
            for html in cases {
                let (ours, theirs) = both(builder, html);
                assert_eq!(ours, theirs, "for {html:?}");
            }
        }
    }

    #[test]
    fn writes_what_html5ever_writes_for_rendered_markdown() {
        let markdown =
            std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../README.md"))
                .expect("the README");
        let html = comrak::markdown_to_html(&markdown, &comrak::Options::default());
        let (ours, theirs) = both(&Builder::default(), &html);
        assert_eq!(ours, theirs);
    }

    /// Generous: a shared CI runner, a debug build. Quadratic took minutes.
    const LIMIT: Duration = Duration::from_secs(20);

    #[test]
    fn many_escapes_in_one_text_take_linear_time() {
        for unit in ["&", "©", "\u{a0}", "& "] {
            for size in [1_000_000, 10_000_000] {
                let html = format!("<p>{}</p>", unit.repeat(size / unit.len()));
                let document = Builder::default().clean(&html);
                let start = Instant::now();
                let out = to_html(&document);
                assert!(
                    start.elapsed() < LIMIT,
                    "{unit:?} × {size}: {:?}",
                    start.elapsed()
                );
                assert!(out.len() >= size);
            }
        }
    }

    #[test]
    fn many_escapes_in_one_attribute_take_linear_time() {
        let mut builder = Builder::default();
        builder.add_generic_attributes(["title"]);
        let html = format!("<p title=\"{}\">x</p>", "&amp;".repeat(1_000_000));
        let document = builder.clean(&html);
        let start = Instant::now();
        let out = to_html(&document);
        assert!(start.elapsed() < LIMIT, "{:?}", start.elapsed());
        assert_eq!(out.len(), "<p title=\"\">x</p>".len() + 5_000_000);
    }
}
