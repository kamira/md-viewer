//! PlantUML, run as `java -jar plantuml.jar` with the source on stdin.

use std::borrow::Cow;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use quick_xml::Reader;
use quick_xml::events::Event;

use super::runner::run_tool;
use super::{DiagramEnv, DiagramError};
use crate::settings::{Settings, Tool, locate, which_on_path};

pub fn plantuml_args(jar: &Path, doc_dir: &Path, layout: &str) -> Vec<OsString> {
    let mut include_path = OsString::from("-Dplantuml.include.path=");
    include_path.push(doc_dir);
    let mut args: Vec<OsString> =
        vec!["-DPLANTUML_SECURITY_PROFILE=ALLOWLIST".into(), include_path];
    // What ALLOWLIST lets PlantUML read. The property is a `;` separated list,
    // so a folder with `;` in its name would allow other folders: none then.
    if !doc_dir.to_string_lossy().contains(';') {
        let mut allowed = OsString::from("-Dplantuml.allowlist.path=");
        allowed.push(doc_dir);
        args.push(allowed);
    }
    args.extend([
        "-Djava.awt.headless=true".into(),
        "-jar".into(),
        jar.into(),
        "-tsvg".into(),
        "-pipe".into(),
        "-charset".into(),
        "UTF-8".into(),
    ]);
    if !layout.is_empty() {
        args.push(format!("-Playout={layout}").into());
    }
    args
}

pub fn render_plantuml(source: &str, env: &DiagramEnv) -> Result<String, DiagramError> {
    let (java, jar) = find(env)?;
    let mut cmd = Command::new(java);
    cmd.args(plantuml_args(
        &jar,
        &env.doc_dir,
        &env.settings.plantuml_layout,
    ));
    let timeout = Duration::from_secs(env.settings.diagram_timeout_secs);
    let output = run_tool(cmd, Some(wrap_plantuml(source).as_bytes()), timeout)?;
    Ok(first_svg(&String::from_utf8_lossy(&output.stdout)).to_string())
}

/// Everything but the source that changes the drawing, or `None` if the source
/// reads files, whose contents a key cannot follow.
pub(super) fn cache_opts(source: &str, env: &DiagramEnv) -> Result<Option<String>, DiagramError> {
    let (_, jar) = find(env)?;
    let reads_files = ["!include", "!import", "!theme", "%load_json"]
        .iter()
        .any(|directive| source.contains(directive));
    // Debug formatting quotes each field, so they cannot run together.
    let opts = (&env.settings.plantuml_layout, &jar, &env.doc_dir);
    Ok((!reads_files).then(|| format!("{opts:?}")))
}

fn find(env: &DiagramEnv) -> Result<(PathBuf, PathBuf), DiagramError> {
    let var = |key: &str| std::env::var(key).ok();
    find_tools(&env.settings, &var, &which_on_path)
}

/// Java and plantuml.jar.
fn find_tools(
    settings: &Settings,
    env: &dyn Fn(&str) -> Option<String>,
    path_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<(PathBuf, PathBuf), DiagramError> {
    let find = |tool| {
        locate(tool, settings, env, path_lookup).ok_or_else(|| DiagramError::missing_tool(tool))
    };
    Ok((find(Tool::Java)?, find(Tool::PlantUmlJar)?))
}

fn wrap_plantuml(source: &str) -> Cow<'_, str> {
    if source.lines().any(|l| l.trim_start().starts_with("@start")) {
        source.into()
    } else {
        format!("@startuml\n{source}\n@enduml").into()
    }
}

/// `-pipe` writes one SVG document per diagram, back to back. Returns the text up
/// to the end of the first one, or all of it if none ends.
fn first_svg(output: &str) -> &str {
    let mut reader = Reader::from_str(output);
    let mut depth = 0usize;
    loop {
        match reader.read_event() {
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::End(_)) if depth > 1 => depth -= 1,
            Ok(Event::End(_)) => break,
            Ok(Event::Empty(_)) if depth == 0 => break,
            Ok(Event::Eof) | Err(_) => return output,
            Ok(_) => {}
        }
    }
    &output[..reader.buffer_position() as usize]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagrams::cache::Cache;
    use crate::diagrams::{DiagramEnv, DiagramError, render_job};
    use crate::render::{DiagramJob, DiagramKind};
    use crate::settings::{Settings, Tool, ToolPaths, locate, which_on_path};
    use std::path::{Path, PathBuf};

    fn strings(args: &[std::ffi::OsString]) -> Vec<&str> {
        args.iter().map(|a| a.to_str().unwrap()).collect()
    }

    #[test]
    fn plantuml_args_include_security_and_layout() {
        let jar = Path::new("p.jar");
        let doc_dir = Path::new("my docs");
        let mut expected = vec![
            "-DPLANTUML_SECURITY_PROFILE=ALLOWLIST",
            "-Dplantuml.include.path=my docs",
            "-Dplantuml.allowlist.path=my docs",
            "-Djava.awt.headless=true",
            "-jar",
            "p.jar",
            "-tsvg",
            "-pipe",
            "-charset",
            "UTF-8",
        ];
        assert_eq!(strings(&plantuml_args(jar, doc_dir, "")), expected);
        expected.push("-Playout=smetana");
        assert_eq!(strings(&plantuml_args(jar, doc_dir, "smetana")), expected);
    }

    // `;` separates the folders of an allowlist.
    #[test]
    fn a_folder_that_reads_as_two_is_not_allowlisted() {
        let args = plantuml_args(Path::new("p.jar"), Path::new("a;b"), "");
        assert!(
            !strings(&args)
                .iter()
                .any(|a| a.starts_with("-Dplantuml.allowlist.path"))
        );
    }

    #[test]
    fn plantuml_wraps_missing_start_tag() {
        assert_eq!(wrap_plantuml("A -> B"), "@startuml\nA -> B\n@enduml");
        // Mentioning the tag in a label is not the tag.
        assert_eq!(
            wrap_plantuml("A -> B : @start"),
            "@startuml\nA -> B : @start\n@enduml"
        );
        for tagged in [
            "@startmindmap\n* a\n@endmindmap",
            "' c\n  @startuml\n@enduml",
        ] {
            assert_eq!(wrap_plantuml(tagged), tagged);
        }
    }

    #[test]
    fn missing_java_reports_missing_tool() {
        let nowhere = Some(PathBuf::from("md-viewer-no-such-file"));
        let settings = Settings {
            tools: ToolPaths {
                java: nowhere.clone(),
                plantuml_jar: nowhere,
                ..ToolPaths::default()
            },
            ..Settings::default()
        };
        let result = find_tools(&settings, &|_| None, &|_| None);
        assert_eq!(result.err(), Some(DiagramError::missing_tool(Tool::Java)));
    }

    #[test]
    fn missing_jar_reports_missing_tool() {
        let result = find_tools(&Settings::default(), &|_| None, &|name| {
            Some(PathBuf::from(name))
        });
        assert_eq!(
            result.err(),
            Some(DiagramError::missing_tool(Tool::PlantUmlJar))
        );
    }

    /// An environment whose "java" is a batch file that prints `out.svg`.
    #[cfg(windows)]
    fn fake_env(dir: &Path) -> DiagramEnv {
        let java = dir.join("java.cmd");
        std::fs::write(&java, "@type \"%~dp0out.svg\"\r\n").unwrap();
        let jar = dir.join("plantuml.jar");
        std::fs::write(&jar, "").unwrap();
        DiagramEnv {
            settings: Settings {
                tools: ToolPaths {
                    java: Some(java),
                    plantuml_jar: Some(jar),
                    ..ToolPaths::default()
                },
                ..Settings::default()
            },
            doc_dir: dir.to_path_buf(),
            cache: Cache::new(None),
            tikz_allowed: false,
        }
    }

    #[cfg(windows)]
    fn drawing(dir: &Path, label: &str) {
        let svg = format!("<?xml version=\"1.0\"?><svg><text>{label}</text></svg>");
        std::fs::write(dir.join("out.svg"), svg).unwrap();
    }

    fn job(source: &str) -> DiagramJob {
        DiagramJob {
            id: "dg-0".into(),
            kind: DiagramKind::PlantUml,
            source: source.into(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn only_the_first_svg_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let env = fake_env(dir.path());
        std::fs::write(
            dir.path().join("out.svg"),
            "<?xml version=\"1.0\"?><svg><svg><g/></svg><text>one</text></svg>\
             <?xml version=\"1.0\"?><svg><text>two</text></svg>",
        )
        .unwrap();
        let svg = render_job(&job("A -> B"), &env).unwrap();
        assert_eq!(svg, "<svg><svg><g/></svg><text>one</text></svg>");
    }

    #[cfg(windows)]
    #[test]
    fn cache_follows_layout_jar_and_document_folder() {
        let dir = tempfile::tempdir().unwrap();
        let mut env = fake_env(dir.path());
        let draw = |env: &DiagramEnv| render_job(&job("A -> B"), env).unwrap();
        drawing(dir.path(), "first");
        assert!(draw(&env).contains("first"));
        drawing(dir.path(), "second");
        assert!(draw(&env).contains("first"), "not cached");

        env.settings.plantuml_layout = String::new();
        assert!(draw(&env).contains("second"), "layout");

        drawing(dir.path(), "third");
        env.doc_dir = dir.path().join("elsewhere");
        assert!(draw(&env).contains("third"), "doc_dir");

        drawing(dir.path(), "fourth");
        let jar = dir.path().join("newer.jar");
        std::fs::write(&jar, "").unwrap();
        env.settings.tools.plantuml_jar = Some(jar);
        assert!(draw(&env).contains("fourth"), "jar");
    }

    #[cfg(windows)]
    #[test]
    fn diagrams_that_read_files_are_not_cached() {
        let dir = tempfile::tempdir().unwrap();
        let env = fake_env(dir.path());
        for source in [
            "!include a.puml",
            "!includesub a.puml!X",
            "!import a.zip",
            "!theme x from themes",
            "!$d = %load_json(\"a.json\")",
        ] {
            drawing(dir.path(), "before");
            assert!(render_job(&job(source), &env).unwrap().contains("before"));
            drawing(dir.path(), "after");
            let svg = render_job(&job(source), &env).unwrap();
            assert!(svg.contains("after"), "{source} was cached");
        }
    }

    /// `None`, after saying so, on a machine without Java or the jar.
    fn real_env() -> Option<DiagramEnv> {
        let settings = Settings::default();
        let env = |key: &str| std::env::var(key).ok();
        if [Tool::Java, Tool::PlantUmlJar]
            .iter()
            .any(|&tool| locate(tool, &settings, &env, &which_on_path).is_none())
        {
            eprintln!("skip: Java or plantuml.jar not found");
            return None;
        }
        Some(DiagramEnv {
            settings,
            doc_dir: std::env::temp_dir(),
            cache: Cache::new(None),
            tikz_allowed: false,
        })
    }

    #[test]
    fn plantuml_real_render() {
        let Some(env) = real_env() else { return };
        let svg = render_plantuml("A -> B: hi", &env).unwrap();
        assert!(svg.contains("<svg"), "{svg}");
    }

    #[test]
    fn plantuml_blocks_includeurl() {
        let Some(env) = real_env() else { return };
        // A local listener stands in for the remote host, so that an attempt to
        // fetch is seen whatever the answer would have been.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}/x.puml", listener.local_addr().unwrap());
        let result = render_plantuml(&format!("!includeurl {url}\nA -> B"), &env);
        assert!(listener.accept().is_err(), "PlantUML connected to {url}");
        assert!(
            matches!(result, Err(DiagramError::Failed { .. })),
            "{result:?}"
        );
    }
}
