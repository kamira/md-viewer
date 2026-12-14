//! Backend diagrams: from a `DiagramJob` to sanitized SVG.

pub mod cache;
pub mod d2;
pub mod pikchr;
pub mod plantuml;
pub mod refs;
pub mod runner;
pub mod tikz;

use std::path::PathBuf;

use serde::Serialize;

use crate::render::{DiagramJob, DiagramKind};
use crate::sanitize::sanitize_svg;
use crate::settings::{Settings, Tool};
use cache::Cache;

#[derive(Serialize, Clone, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum DiagramError {
    MissingTool {
        tool: String,
        hint: String,
    },
    Failed {
        message: String,
    },
    Timeout {
        secs: u64,
    },
    /// TikZ runs TeX, which the user has not agreed to for this document.
    ConsentRequired,
}

impl DiagramError {
    /// The error for a tool that [`crate::settings::locate`] did not find.
    pub fn missing_tool(tool: Tool) -> Self {
        let (tool, hint) = match tool {
            Tool::Java => (
                "Java",
                "請安裝 Java 並下載 plantuml.jar，再到「設定」指定路徑。",
            ),
            Tool::PlantUmlJar => (
                "plantuml.jar",
                "請下載 plantuml.jar，並在設定檔的 tools.plantuml_jar 指定路徑，或設定環境變數 PLANTUML_JAR。",
            ),
            Tool::D2 => (
                "d2",
                "請從 d2lang.com 安裝 d2，或在設定檔的 tools.d2 指定路徑。",
            ),
            Tool::Xelatex | Tool::Latex | Tool::Dvisvgm => (
                "TeX",
                "請安裝 TeX Live 或 MiKTeX（需含 xelatex 與 dvisvgm）。",
            ),
        };
        DiagramError::MissingTool {
            tool: tool.into(),
            hint: hint.into(),
        }
    }
}

pub struct DiagramEnv {
    pub settings: Settings,
    pub doc_dir: PathBuf,
    pub cache: Cache,
    /// Whether the user agreed to run TeX for this document.
    pub tikz_allowed: bool,
}

/// Returns sanitized SVG.
pub fn render_job(job: &DiagramJob, env: &DiagramEnv) -> Result<String, DiagramError> {
    if matches!(job.kind, DiagramKind::Tikz) && !env.tikz_allowed {
        return Err(DiagramError::ConsentRequired);
    }
    // These two run without asking, so what they may reach is checked first.
    match job.kind {
        DiagramKind::PlantUml => refs::check_plantuml(&job.source)?,
        DiagramKind::D2 => refs::check_d2(&job.source)?,
        DiagramKind::Tikz | DiagramKind::Pikchr => {}
    }
    let kind = match job.kind {
        DiagramKind::PlantUml => "plantuml",
        DiagramKind::D2 => "d2",
        DiagramKind::Tikz => "tikz",
        DiagramKind::Pikchr => "pikchr",
    };
    // `None` if the drawing must not be cached.
    let opts = match job.kind {
        DiagramKind::PlantUml => plantuml::cache_opts(&job.source, env)?,
        DiagramKind::D2 => Some(d2::cache_opts(env)?),
        DiagramKind::Tikz => Some(tikz::cache_opts(&job.source, env)?),
        DiagramKind::Pikchr => Some(String::new()),
    };
    let key = opts.map(|opts| Cache::key(kind, &opts, &job.source));
    // The disk copy can be edited or damaged, so it is sanitized again.
    if let Some(svg) = key
        .as_ref()
        .and_then(|key| env.cache.get(key))
        .map(|svg| sanitize_svg(&svg))
        && !svg.is_empty()
    {
        return Ok(svg);
    }

    let drawn = match job.kind {
        DiagramKind::Pikchr => pikchr::render(&job.source)?,
        DiagramKind::PlantUml => plantuml::render_plantuml(&job.source, env)?,
        DiagramKind::D2 => d2::render_d2(&job.source, env)?,
        DiagramKind::Tikz => tikz::render_tikz(&job.source, env)?,
    };
    let svg = sanitize_svg(&drawn);
    if svg.is_empty() {
        return Err(DiagramError::Failed {
            message: "繪圖結果不是有效的 SVG".into(),
        });
    }
    if let Some(key) = key {
        env.cache.put(&key, &svg);
    }
    Ok(svg)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::DiagramKind;

    fn env() -> DiagramEnv {
        DiagramEnv {
            settings: Settings::default(),
            doc_dir: std::env::temp_dir(),
            cache: Cache::new(None),
            tikz_allowed: false,
        }
    }

    fn job(kind: DiagramKind, source: &str) -> DiagramJob {
        DiagramJob {
            id: "dg-0".into(),
            kind,
            source: source.into(),
        }
    }

    #[test]
    fn cache_hit_skips_render() {
        let env = env();
        // Not Pikchr source, so only the cache can answer.
        env.cache
            .put(&Cache::key("pikchr", "", "x -> y"), "<svg><g/></svg>");
        let svg = render_job(&job(DiagramKind::Pikchr, "x -> y"), &env);
        assert_eq!(svg.as_deref(), Ok("<svg><g/></svg>"));
    }

    #[test]
    fn cache_hit_is_sanitized_again() {
        let env = env();
        env.cache.put(
            &Cache::key("pikchr", "", "x"),
            "<svg><script>x()</script></svg>",
        );
        let svg = render_job(&job(DiagramKind::Pikchr, "x"), &env).unwrap();
        assert!(!svg.contains("script"), "{svg}");
    }

    #[test]
    fn render_job_sanitizes_and_caches_pikchr() {
        let env = env();
        let source = r#"box "A"; arrow; box "B""#;
        let svg = render_job(&job(DiagramKind::Pikchr, source), &env).unwrap();
        assert!(svg.starts_with("<svg"), "{svg}");
        assert!(svg.contains(">A</text>"), "{svg}");
        assert_eq!(env.cache.get(&Cache::key("pikchr", "", source)), Some(svg));
    }

    #[test]
    fn render_job_does_not_cache_failures() {
        let env = env();
        for source in ["box box box (((", "", "# only a comment"] {
            let result = render_job(&job(DiagramKind::Pikchr, source), &env);
            assert!(
                matches!(result, Err(DiagramError::Failed { .. })),
                "{source:?}: {result:?}"
            );
            assert_eq!(env.cache.get(&Cache::key("pikchr", "", source)), None);
        }
    }

    #[test]
    fn missing_tool_carries_the_fixed_hints() {
        let tex = "請安裝 TeX Live 或 MiKTeX（需含 xelatex 與 dvisvgm）。";
        for (tool, name, hint) in [
            (
                Tool::Java,
                "Java",
                "請安裝 Java 並下載 plantuml.jar，再到「設定」指定路徑。",
            ),
            (
                Tool::PlantUmlJar,
                "plantuml.jar",
                "請下載 plantuml.jar，並在設定檔的 tools.plantuml_jar 指定路徑，或設定環境變數 PLANTUML_JAR。",
            ),
            (
                Tool::D2,
                "d2",
                "請從 d2lang.com 安裝 d2，或在設定檔的 tools.d2 指定路徑。",
            ),
            (Tool::Xelatex, "TeX", tex),
            (Tool::Latex, "TeX", tex),
            (Tool::Dvisvgm, "TeX", tex),
        ] {
            assert_eq!(
                DiagramError::missing_tool(tool),
                DiagramError::MissingTool {
                    tool: name.into(),
                    hint: hint.into()
                }
            );
        }
    }

    #[test]
    fn tikz_needs_consent_before_anything_else() {
        let env = env();
        // Neither a scan, a search for TeX nor the cache may answer first.
        for source in [r"\draw (0,0)--(1,1);", r"\input{x}"] {
            assert_eq!(
                render_job(&job(DiagramKind::Tikz, source), &env),
                Err(DiagramError::ConsentRequired)
            );
        }
        assert_eq!(
            serde_json::to_string(&DiagramError::ConsentRequired).unwrap(),
            r#"{"type":"consentRequired"}"#
        );
    }

    // Neither a search for the tool nor the cache may answer first.
    #[test]
    fn remote_references_are_refused_before_any_tool() {
        let env = env();
        for (kind, source) in [
            (DiagramKind::PlantUml, "!include //server/a.puml"),
            (DiagramKind::D2, "...@//server/a"),
        ] {
            let result = render_job(&job(kind, source), &env);
            assert!(
                matches!(&result, Err(DiagramError::Failed { message })
                    if message.starts_with("不允許的引用路徑：//server/a")),
                "{result:?}"
            );
        }
    }

    #[test]
    fn errors_serialize_with_a_camel_case_tag() {
        let json = |e: DiagramError| serde_json::to_string(&e).unwrap();
        assert_eq!(
            json(DiagramError::missing_tool(Tool::D2)).split(',').next(),
            Some(r#"{"type":"missingTool""#)
        );
        assert_eq!(
            json(DiagramError::Timeout { secs: 15 }),
            r#"{"type":"timeout","secs":15}"#
        );
        assert_eq!(
            json(DiagramError::Failed {
                message: "m".into()
            }),
            r#"{"type":"failed","message":"m"}"#
        );
    }

    #[test]
    fn pikchr_text_may_use_html_entities() {
        let svg = render_job(
            &job(DiagramKind::Pikchr, r#"box "a &rarr; b&nbsp;c""#),
            &env(),
        )
        .unwrap();
        assert!(svg.contains("&#x2192;"), "{svg}");
    }
}
