//! TikZ, typeset by LaTeX and converted by dvisvgm.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use super::runner::{run_tool, run_tool_in};
use super::{DiagramEnv, DiagramError};
use crate::settings::{Settings, Tool, locate, which_on_path};

const PICTURE: &str = r"\begin{tikzpicture}";
/// Without this pgf draws with PDF specials under xelatex and PostScript under
/// latex, neither of which dvisvgm turns into lines without help.
const DRIVER: &str = "\\def\\pgfsysdriver{pgfsys-dvisvgm.def}\n";
/// Commands that read files, whose contents a cache key cannot follow.
const READS_FILES: [&str; 4] = [r"\input", r"\include", r"\openin", "table"];
const MAX_MESSAGE_CHARS: usize = 2000;
const MAX_SVG_BYTES: u64 = 32 * 1024 * 1024;

pub struct TikzDoc {
    pub preamble: String,
    pub body: String,
}

/// Everything from the first picture on is the body. A source without one is all
/// body.
pub fn split_tikz(source: &str) -> TikzDoc {
    let (preamble, body) = source.split_at(source.find(PICTURE).unwrap_or(0));
    TikzDoc {
        preamble: preamble.into(),
        body: body.into(),
    }
}

/// The whole LaTeX document. `cjk_font` needs xelatex.
pub fn wrap_tikz(doc: &TikzDoc, cjk_font: Option<&str>) -> String {
    let cjk = cjk_font.map_or_else(String::new, |font| {
        format!("\\usepackage{{xeCJK}}\\setCJKmainfont{{{font}}}\n")
    });
    let body = if doc.body.contains(PICTURE) {
        doc.body.clone()
    } else {
        format!("{PICTURE}\n{}\n\\end{{tikzpicture}}", doc.body)
    };
    format!(
        "\\documentclass[tikz,border=2pt]{{standalone}}\n\
         \\usepackage{{pgfplots}}\\pgfplotsset{{compat=newest}}\n\
         {cjk}{}\n\\begin{{document}}\n{body}\n\\end{{document}}\n",
        doc.preamble
    )
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Engine {
    Xelatex,
    Latex,
}

#[derive(Debug, PartialEq)]
struct Toolchain {
    engine: Engine,
    tex: PathBuf,
    dvisvgm: PathBuf,
}

/// Each tool run has the whole time limit.
pub fn render_tikz(source: &str, env: &DiagramEnv) -> Result<String, DiagramError> {
    compile(&find(env)?, source, &env.settings)
}

/// Everything but the source that changes the drawing, or `None` if the source
/// reads files.
pub(super) fn cache_opts(source: &str, env: &DiagramEnv) -> Result<Option<String>, DiagramError> {
    let tools = find(env)?;
    let reads_files = READS_FILES.iter().any(|command| source.contains(command));
    Ok((!reads_files).then(|| opts(&tools, &env.settings.tikz_cjk_font)))
}

fn opts(tools: &Toolchain, cjk_font: &str) -> String {
    // Debug formatting quotes each field, so they cannot run together.
    let fields = (tools.engine, &tools.tex, &tools.dvisvgm, cjk_font);
    format!("{fields:?}")
}

fn find(env: &DiagramEnv) -> Result<Toolchain, DiagramError> {
    let var = |key: &str| std::env::var(key).ok();
    find_tools(&env.settings, &var, &which_on_path)
}

/// xelatex, or latex without it, and dvisvgm.
fn find_tools(
    settings: &Settings,
    env: &dyn Fn(&str) -> Option<String>,
    path_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Result<Toolchain, DiagramError> {
    let find = |tool| locate(tool, settings, env, path_lookup);
    let missing = || DiagramError::missing_tool(Tool::Xelatex);
    let (engine, tex) = find(Tool::Xelatex)
        .map(|path| (Engine::Xelatex, path))
        .or_else(|| find(Tool::Latex).map(|path| (Engine::Latex, path)))
        .ok_or_else(missing)?;
    let dvisvgm = find(Tool::Dvisvgm).ok_or_else(missing)?;
    Ok(Toolchain {
        engine,
        tex,
        dvisvgm,
    })
}

fn compile(tools: &Toolchain, source: &str, settings: &Settings) -> Result<String, DiagramError> {
    let timeout = Duration::from_secs(settings.diagram_timeout_secs);
    let (cjk_font, output) = match tools.engine {
        Engine::Xelatex => (Some(settings.tikz_cjk_font.as_str()), "doc.xdv"),
        Engine::Latex => (None, "doc.dvi"),
    };
    let cjk_font = cjk_font.filter(|font| !font.is_empty());

    let dir = tempfile::TempDir::new().map_err(failed)?;
    let document = wrap_tikz(&split_tikz(source), cjk_font);
    fs::write(dir.path().join("doc.tex"), format!("{DRIVER}{document}")).map_err(failed)?;

    let mut tex = Command::new(&tools.tex);
    // MiKTeX downloads missing packages unless told not to; TeX Live does not
    // know the option.
    if is_miktex(&tools.tex, timeout)? {
        tex.arg("--disable-installer");
    }
    tex.arg("-no-shell-escape");
    if tools.engine == Engine::Xelatex {
        tex.arg("-no-pdf");
    }
    tex.args(["-interaction=nonstopmode", "-halt-on-error", "doc.tex"]);
    let run = run_tool_in(tex, dir.path(), None, timeout)?;
    if !run.success {
        let log = read_lossy(&dir.path().join("doc.log"));
        let stdout = String::from_utf8_lossy(&run.stdout);
        return Err(DiagramError::Failed {
            message: failure_message(&log, &stdout, run.stderr),
        });
    }

    let mut dvisvgm = Command::new(&tools.dvisvgm);
    dvisvgm.args(["--no-fonts", "--exact-bbox", output, "-o", "doc.svg"]);
    let run = run_tool_in(dvisvgm, dir.path(), None, timeout)?;
    let svg = dir.path().join("doc.svg");
    let size = fs::metadata(&svg).map(|file| file.len());
    match size {
        Ok(size) if run.success && size > MAX_SVG_BYTES => Err(DiagramError::Failed {
            message: "輸出過大".into(),
        }),
        Ok(_) if run.success => Ok(read_lossy(&svg)),
        _ => Err(DiagramError::Failed {
            message: run.stderr,
        }),
    }
}

fn is_miktex(tex: &Path, timeout: Duration) -> Result<bool, DiagramError> {
    let mut cmd = Command::new(tex);
    cmd.arg("--version");
    let version = run_tool(cmd, None, timeout)?.stdout;
    Ok(String::from_utf8_lossy(&version).contains("MiKTeX"))
}

/// LaTeX reports its errors in the log and on stdout, not on stderr.
fn failure_message(log: &str, stdout: &str, stderr: String) -> String {
    let errors = [log, stdout]
        .into_iter()
        .map(error_lines)
        .find(|errors| !errors.is_empty());
    if let Some(errors) = errors {
        return errors.chars().take(MAX_MESSAGE_CHARS).collect();
    }
    let stdout = stdout.trim();
    if stdout.is_empty() {
        return stderr;
    }
    let skip = stdout.chars().count().saturating_sub(MAX_MESSAGE_CHARS);
    stdout.chars().skip(skip).collect()
}

/// The lines that start with `!`, each with the two that follow it.
fn error_lines(log: &str) -> String {
    let mut wanted = 0;
    let lines: Vec<&str> = log
        .lines()
        .filter(|line| {
            if line.starts_with('!') {
                wanted = 3;
            }
            let keep = wanted > 0;
            wanted -= usize::from(keep);
            keep
        })
        .collect();
    lines.join("\n")
}

/// Empty for a file that cannot be read. A log need not be UTF-8.
fn read_lossy(path: &Path) -> String {
    fs::read(path)
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

fn failed(error: std::io::Error) -> DiagramError {
    DiagramError::Failed {
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagrams::cache::Cache;
    use crate::diagrams::render_job;
    use crate::render::{DiagramJob, DiagramKind};
    use crate::settings::ToolPaths;

    const PICTURE: &str = "\\begin{tikzpicture}\\draw (0,0)--(1,1);\\end{tikzpicture}";

    #[test]
    fn split_moves_preamble() {
        let doc = split_tikz(&format!("\\usetikzlibrary{{arrows}}\n{PICTURE}"));
        assert!(doc.preamble.contains("\\usetikzlibrary{arrows}"));
        assert!(!doc.preamble.contains("tikzpicture"));
        assert_eq!(doc.body, PICTURE);
    }

    #[test]
    fn bare_body_gets_environment() {
        let doc = split_tikz("\\draw (0,0)--(1,1);");
        assert_eq!(doc.preamble, "");
        let tex = wrap_tikz(&doc, None);
        assert!(
            tex.contains("\\begin{tikzpicture}\n\\draw (0,0)--(1,1);\n\\end{tikzpicture}\n"),
            "{tex}"
        );
        // A picture that has its environment is not wrapped twice.
        let tex = wrap_tikz(&split_tikz(PICTURE), None);
        assert_eq!(tex.matches("\\begin{tikzpicture}").count(), 1, "{tex}");
    }

    #[test]
    fn wrap_adds_xecjk_only_with_font() {
        let doc = TikzDoc {
            preamble: "\\usetikzlibrary{arrows}\n".into(),
            body: PICTURE.into(),
        };
        let head = "\\documentclass[tikz,border=2pt]{standalone}\n\
                    \\usepackage{pgfplots}\\pgfplotsset{compat=newest}\n";
        let tail = format!(
            "\\usetikzlibrary{{arrows}}\n\n\\begin{{document}}\n{PICTURE}\n\\end{{document}}\n"
        );
        assert_eq!(wrap_tikz(&doc, None), format!("{head}{tail}"));
        assert_eq!(
            wrap_tikz(&doc, Some("Microsoft JhengHei")),
            format!("{head}\\usepackage{{xeCJK}}\\setCJKmainfont{{Microsoft JhengHei}}\n{tail}")
        );
    }

    #[test]
    fn extracts_latex_error_lines() {
        let log = "This is XeTeX\n! Undefined control sequence.\nl.5 \\drwa\n  (0,0);\nnoise\n\
                   ! Emergency stop.\n! again\nl.9 x\ny\nz\n";
        assert_eq!(
            error_lines(log),
            "! Undefined control sequence.\nl.5 \\drwa\n  (0,0);\n\
             ! Emergency stop.\n! again\nl.9 x\ny"
        );
        assert_eq!(error_lines("This is XeTeX\nall fine\n"), "");
    }

    fn found(names: &'static [&str]) -> impl Fn(&str) -> Option<PathBuf> {
        move |name| {
            let stem = name.trim_end_matches(std::env::consts::EXE_SUFFIX);
            names.contains(&stem).then(|| PathBuf::from(stem))
        }
    }

    #[test]
    fn xelatex_is_preferred_and_latex_is_the_fallback() {
        let find = |names| find_tools(&Settings::default(), &|_| None, &found(names));
        let tools = find(&["xelatex", "latex", "dvisvgm"]).unwrap();
        assert_eq!(tools.engine, Engine::Xelatex);
        assert_eq!(tools.tex, Path::new("xelatex"));
        assert_eq!(tools.dvisvgm, Path::new("dvisvgm"));
        let tools = find(&["latex", "dvisvgm"]).unwrap();
        assert_eq!(tools.engine, Engine::Latex);
        assert_eq!(tools.tex, Path::new("latex"));
    }

    #[test]
    fn missing_tex_or_dvisvgm_reports_missing_tool() {
        for names in [&["dvisvgm"][..], &["xelatex", "latex"], &[]] {
            let result = find_tools(&Settings::default(), &|_| None, &found(names));
            assert_eq!(
                result.err(),
                Some(DiagramError::missing_tool(Tool::Xelatex)),
                "{names:?}"
            );
        }
    }

    /// Batch files standing in for TeX and dvisvgm. They leave what they were
    /// given next to themselves: `<name>.args` and the source as `seen.tex`.
    #[cfg(windows)]
    struct Fake {
        dir: tempfile::TempDir,
    }

    #[cfg(windows)]
    impl Fake {
        fn new() -> Fake {
            let fake = Fake {
                dir: tempfile::tempdir().unwrap(),
            };
            let tex = [
                "@echo off",
                "if \"%~1\"==\"--version\" (type \"%~dp0version.txt\" 2>nul & exit /b 0)",
                "echo %*> \"%~dp0%~n0.args\"",
                "copy /y doc.tex \"%~dp0seen.tex\" >nul",
                "if exist \"%~dp0log.txt\" copy /y \"%~dp0log.txt\" doc.log >nul",
                "if exist \"%~dp0stdout.txt\" (type \"%~dp0stdout.txt\" & exit /b 1)",
                "echo x> doc.xdv",
                "echo x> doc.dvi",
            ];
            let dvisvgm = [
                "@echo off",
                "echo %*> \"%~dp0dvisvgm.args\"",
                "if not exist %3 (echo no input>&2 & exit /b 1)",
                "copy /y \"%~dp0out.svg\" %5 >nul",
            ];
            fake.write("xelatex.cmd", &tex.join("\r\n"));
            fake.write("latex.cmd", &tex.join("\r\n"));
            fake.write("dvisvgm.cmd", &dvisvgm.join("\r\n"));
            fake.drawing("drawn");
            fake
        }

        fn write(&self, name: &str, text: &str) {
            fs::write(self.dir.path().join(name), text).unwrap();
        }

        fn read(&self, name: &str) -> String {
            fs::read_to_string(self.dir.path().join(name)).unwrap()
        }

        /// The arguments a tool got, without the quotes batch files may see.
        fn args(&self, tool: &str) -> Vec<String> {
            let args = self.read(&format!("{tool}.args")).replace('"', "");
            args.split_whitespace().map(String::from).collect()
        }

        fn drawing(&self, label: &str) {
            self.write("out.svg", &format!("<svg><text>{label}</text></svg>"));
        }

        fn tools(&self, engine: Engine) -> Toolchain {
            let tex = match engine {
                Engine::Xelatex => "xelatex.cmd",
                Engine::Latex => "latex.cmd",
            };
            Toolchain {
                engine,
                tex: self.dir.path().join(tex),
                dvisvgm: self.dir.path().join("dvisvgm.cmd"),
            }
        }

        fn env(&self) -> DiagramEnv {
            let file = |name: &str| Some(self.dir.path().join(name));
            DiagramEnv {
                settings: Settings {
                    tools: ToolPaths {
                        xelatex: file("xelatex.cmd"),
                        dvisvgm: file("dvisvgm.cmd"),
                        ..ToolPaths::default()
                    },
                    ..Settings::default()
                },
                doc_dir: self.dir.path().to_path_buf(),
                cache: Cache::new(None),
            }
        }

        fn draw(&self, engine: Engine) -> Result<String, DiagramError> {
            compile(&self.tools(engine), PICTURE, &Settings::default())
        }

        fn failure(&self) -> String {
            match self.draw(Engine::Xelatex) {
                Err(DiagramError::Failed { message }) => message,
                other => panic!("{other:?}"),
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn xelatex_route_runs_both_steps_with_the_safety_flags() {
        let fake = Fake::new();
        let svg = fake.draw(Engine::Xelatex).unwrap();
        assert_eq!(svg, "<svg><text>drawn</text></svg>");
        assert_eq!(
            fake.args("xelatex"),
            [
                "-no-shell-escape",
                "-no-pdf",
                "-interaction=nonstopmode",
                "-halt-on-error",
                "doc.tex"
            ]
        );
        assert_eq!(
            fake.args("dvisvgm"),
            ["--no-fonts", "--exact-bbox", "doc.xdv", "-o", "doc.svg"]
        );
        let wrapped = wrap_tikz(&split_tikz(PICTURE), Some("Microsoft JhengHei"));
        assert_eq!(
            fake.read("seen.tex"),
            format!("\\def\\pgfsysdriver{{pgfsys-dvisvgm.def}}\n{wrapped}")
        );
    }

    #[cfg(windows)]
    #[test]
    fn latex_route_reads_the_dvi_and_leaves_out_xecjk() {
        let fake = Fake::new();
        fake.draw(Engine::Latex).unwrap();
        assert_eq!(
            fake.args("latex"),
            [
                "-no-shell-escape",
                "-interaction=nonstopmode",
                "-halt-on-error",
                "doc.tex"
            ]
        );
        assert_eq!(
            fake.args("dvisvgm"),
            ["--no-fonts", "--exact-bbox", "doc.dvi", "-o", "doc.svg"]
        );
        assert!(!fake.read("seen.tex").contains("xeCJK"));
    }

    /// MiKTeX downloads missing packages unless told not to.
    #[cfg(windows)]
    #[test]
    fn miktex_is_told_not_to_install_packages() {
        let fake = Fake::new();
        fake.write("version.txt", "MiKTeX-XeTeX 4.15 (MiKTeX 24.1)\r\n");
        for (engine, name) in [(Engine::Xelatex, "xelatex"), (Engine::Latex, "latex")] {
            fake.draw(engine).unwrap();
            let args = fake.args(name);
            assert_eq!(args[..2], ["--disable-installer", "-no-shell-escape"]);
        }
    }

    #[cfg(windows)]
    #[test]
    fn failure_message_comes_from_the_log() {
        let fake = Fake::new();
        fake.write("stdout.txt", "chatter\r\n");
        fake.write(
            "log.txt",
            "preamble\r\n! Undefined control sequence.\r\nl.5 \\drwa\r\n  (0,0);\r\nmore\r\n",
        );
        assert_eq!(
            fake.failure(),
            "! Undefined control sequence.\nl.5 \\drwa\n  (0,0);"
        );
    }

    #[cfg(windows)]
    #[test]
    fn failure_message_falls_back_to_stdout() {
        let fake = Fake::new();
        fake.write("stdout.txt", "I can't find the format file\r\n");
        assert_eq!(fake.failure(), "I can't find the format file");

        // The end of a long output says what went wrong.
        fake.write("stdout.txt", &format!("{}the end\r\n", "x".repeat(5000)));
        let message = fake.failure();
        assert_eq!(message.chars().count(), 2000);
        assert!(message.ends_with("the end"));
    }

    #[cfg(windows)]
    #[test]
    fn dvisvgm_failures_are_reported() {
        let fake = Fake::new();
        fake.write("dvisvgm.cmd", "@echo bad dvi>&2\r\n@exit /b 1\r\n");
        assert_eq!(fake.failure().trim(), "bad dvi");

        // Ending well without writing the drawing is a failure too.
        fake.write("dvisvgm.cmd", "@echo no pages>&2\r\n");
        assert_eq!(fake.failure().trim(), "no pages");
    }

    fn job(source: &str) -> DiagramJob {
        DiagramJob {
            id: "dg-0".into(),
            kind: DiagramKind::Tikz,
            source: source.into(),
        }
    }

    #[cfg(windows)]
    #[test]
    fn cache_follows_the_font_and_the_tools() {
        let fake = Fake::new();
        let mut env = fake.env();
        let draw = |env: &DiagramEnv| render_job(&job(PICTURE), env).unwrap();
        assert!(draw(&env).contains("drawn"));
        fake.drawing("second");
        assert!(draw(&env).contains("drawn"), "not cached");

        env.settings.tikz_cjk_font = "SimSun".into();
        assert!(draw(&env).contains("second"), "font");

        fake.drawing("third");
        fs::copy(
            fake.dir.path().join("dvisvgm.cmd"),
            fake.dir.path().join("newer.cmd"),
        )
        .unwrap();
        env.settings.tools.dvisvgm = Some(fake.dir.path().join("newer.cmd"));
        assert!(draw(&env).contains("third"), "dvisvgm");
    }

    #[test]
    fn cache_key_tells_the_engines_apart() {
        let tools = |engine| Toolchain {
            engine,
            tex: "tex".into(),
            dvisvgm: "dvisvgm".into(),
        };
        let font = "SimSun";
        assert_ne!(
            opts(&tools(Engine::Xelatex), font),
            opts(&tools(Engine::Latex), font)
        );
    }

    #[cfg(windows)]
    #[test]
    fn drawings_that_read_files_are_not_cached() {
        let fake = Fake::new();
        let env = fake.env();
        for source in [
            "\\input{a.tex}",
            "\\node{\\includegraphics{a.png}};",
            "\\addplot table {a.dat};",
        ] {
            fake.drawing("before");
            assert!(render_job(&job(source), &env).unwrap().contains("before"));
            fake.drawing("after");
            let svg = render_job(&job(source), &env).unwrap();
            assert!(svg.contains("after"), "{source} was cached");
        }
    }

    #[test]
    fn tikz_real_render_with_cjk() {
        let settings = Settings::default();
        let env = |key: &str| std::env::var(key).ok();
        if [Tool::Xelatex, Tool::Dvisvgm]
            .iter()
            .any(|&tool| locate(tool, &settings, &env, &which_on_path).is_none())
        {
            eprintln!("skip: xelatex or dvisvgm not found");
            return;
        }
        let env = DiagramEnv {
            settings,
            doc_dir: std::env::temp_dir(),
            cache: Cache::new(None),
        };
        let svg = render_tikz("\\draw (0,0) -- (2,0) node[right] {中文};", &env).unwrap();
        assert!(svg.contains("<svg"), "{svg}");
        // The line itself, not only the letters, has to be there.
        assert!(svg.contains("stroke"), "{svg}");
    }
}
