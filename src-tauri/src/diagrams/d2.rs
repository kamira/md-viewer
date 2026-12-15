//! D2, run with the source on stdin and the SVG on stdout.

use std::ffi::OsString;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use super::runner::run_tool;
use super::{DiagramEnv, DiagramError};
use crate::settings::{Settings, Tool, locate, which_on_path};

/// Read stdin, write stdout. Bundling is off because d2 would download remote
/// icons to inline them; [`render_job`](super::render_job) drops the links left.
pub fn d2_args() -> Vec<OsString> {
    vec!["--bundle=false".into(), "-".into(), "-".into()]
}

pub fn render_d2(source: &str, env: &DiagramEnv) -> Result<String, DiagramError> {
    let mut cmd = Command::new(find(env)?);
    cmd.args(d2_args());
    let timeout = Duration::from_secs(env.settings.diagram_timeout_secs);
    let output = run_tool(cmd, Some(source.as_bytes()), timeout)?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Everything but the source that changes the drawing.
pub(super) fn cache_opts(env: &DiagramEnv) -> Result<String, DiagramError> {
    Ok(format!("{:?}", find(env)?))
}

fn find(env: &DiagramEnv) -> Result<PathBuf, DiagramError> {
    let var = |key: &str| std::env::var(key).ok();
    find_d2(&env.settings, &var, &which_on_path)
}

fn find_d2(
    settings: &Settings,
    env: &dyn Fn(&str) -> Option<String>,
    path_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<PathBuf, DiagramError> {
    locate(Tool::D2, settings, env, path_lookup).ok_or_else(|| DiagramError::missing_tool(Tool::D2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagrams::cache::Cache;
    use crate::diagrams::{DiagramEnv, DiagramError, render_job};
    use crate::render::{DiagramJob, DiagramKind};
    use crate::settings::{Settings, Tool, ToolPaths, locate, which_on_path};
    use std::path::{Path, PathBuf};

    #[test]
    fn d2_reads_stdin_and_writes_stdout_without_bundling() {
        // Bundling, on by default, downloads every remote icon.
        assert_eq!(d2_args(), ["--bundle=false", "-", "-"]);
    }

    /// Unbundled, d2 leaves a remote icon as a link, which must not survive.
    #[cfg(windows)]
    #[test]
    fn remote_icon_links_are_stripped() {
        let dir = tempfile::tempdir().unwrap();
        let d2 = dir.path().join("d2.cmd");
        std::fs::write(&d2, "@type \"%~dp0out.svg\"\r\n").unwrap();
        std::fs::write(
            dir.path().join("out.svg"),
            r#"<?xml version="1.0"?><svg xmlns:xlink="http://www.w3.org/1999/xlink"><svg><image href="https://icons.example/a.svg" width="8"/><image xlink:href="https://icons.example/b.svg"/></svg></svg>"#,
        )
        .unwrap();
        let env = DiagramEnv {
            settings: Settings {
                tools: ToolPaths {
                    d2: Some(d2),
                    ..ToolPaths::default()
                },
                ..Settings::default()
            },
            doc_dir: dir.path().to_path_buf(),
            cache: Cache::new(None),
            tikz_allowed: false,
        };
        let job = DiagramJob {
            id: "dg-0".into(),
            kind: DiagramKind::D2,
            source: "a: {icon: https://icons.example/a.svg}".into(),
        };
        let svg = render_job(&job, &env).unwrap();
        assert!(svg.contains(r#"<image width="8"/>"#), "{svg}");
        assert!(!svg.contains("https://"), "{svg}");
    }

    #[test]
    fn missing_d2_reports_missing_tool() {
        let settings = Settings {
            tools: ToolPaths {
                d2: Some(PathBuf::from("md-viewer-no-such-file")),
                ..ToolPaths::default()
            },
            ..Settings::default()
        };
        let result = find_d2(&settings, &|_| None, &|_| None);
        assert_eq!(result.err(), Some(DiagramError::missing_tool(Tool::D2)));
    }

    /// A batch file standing in for d2: it prints an SVG that holds `label` and,
    /// as a second text, the line it read from stdin.
    #[cfg(windows)]
    fn fake_d2(dir: &Path, name: &str, label: &str) -> PathBuf {
        let path = dir.join(name);
        let script = format!(
            "@echo off\r\nset /p line=\r\necho ^<svg^>^<text^>{label}^</text^>^<text^>%line%^</text^>^</svg^>\r\n"
        );
        std::fs::write(&path, script).unwrap();
        path
    }

    #[cfg(windows)]
    #[test]
    fn render_job_draws_with_d2_and_caches_per_binary() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = DiagramEnv {
            settings: Settings {
                tools: ToolPaths {
                    d2: Some(fake_d2(dir.path(), "d2.cmd", "first")),
                    ..ToolPaths::default()
                },
                ..Settings::default()
            },
            doc_dir: dir.path().to_path_buf(),
            cache: Cache::new(None),
            tikz_allowed: false,
        };
        let job = DiagramJob {
            id: "dg-0".into(),
            kind: DiagramKind::D2,
            source: "hello".into(),
        };
        let expected = "<svg><text>first</text><text>hello</text></svg>";
        assert_eq!(render_job(&job, &env).unwrap().trim(), expected);

        fake_d2(dir.path(), "d2.cmd", "second");
        assert_eq!(render_job(&job, &env).unwrap().trim(), expected);

        env.settings.tools.d2 = Some(fake_d2(dir.path(), "other.cmd", "other"));
        assert!(render_job(&job, &env).unwrap().contains("other"));
    }

    #[test]
    fn d2_real_render() {
        let settings = Settings::default();
        let env = |key: &str| std::env::var(key).ok();
        if locate(Tool::D2, &settings, &env, &which_on_path).is_none() {
            eprintln!("skip: d2 not found");
            return;
        }
        let env = DiagramEnv {
            settings,
            doc_dir: std::env::temp_dir(),
            cache: Cache::new(None),
            tikz_allowed: false,
        };
        let svg = render_d2("x -> y", &env).unwrap();
        assert!(svg.contains("<svg"), "{svg}");
    }
}
