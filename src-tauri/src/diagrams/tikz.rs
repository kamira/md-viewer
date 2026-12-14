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
const REFUSED: &str = "TikZ 原始碼含不允許的檔案存取指令";
/// Control words that open a file, or that can spell one that does.
const FORBIDDEN_COMMANDS: [&str; 45] = [
    // Read or write a file.
    "input",
    "include",
    "InputIfFileExists",
    "IfFileExists",
    "openin",
    "openout",
    "read",
    "readline",
    "verbatiminput",
    "lstinputlisting",
    "csvreader",
    "csvautotabular",
    "filesize",
    "filedump",
    "filemoddate",
    "mdfivesum",
    "pdffilesize",
    "pdffiledump",
    "pdffilemoddate",
    "pdfmdfivesum",
    "import",
    "subimport",
    "CatchFileDef",
    "CatchFileEdef",
    // Load a picture, a table, a font or anything a driver is told to.
    "includegraphics",
    "pgfimage",
    "pgfdeclareimage",
    "XeTeXpicfile",
    "XeTeXpdffile",
    "pgfplotstableread",
    "pgfplotstabletypeset",
    "pgfplotstabletypesetfile",
    "pgfplotxyfile",
    "pgfplotxyzfile",
    "pdfximage",
    "font",
    "special",
    // Build a command name that is not written out.
    "catcode",
    "csname",
    "string",
    "scantokens",
    "makeatletter",
    "ExplSyntaxOn",
    "lowercase",
    "uppercase",
];
/// Commands whose argument is a file name; only a bare name is allowed.
const LOADERS: [&str; 7] = [
    "usepackage",
    "RequirePackage",
    "documentclass",
    "LoadClass",
    "usetikzlibrary",
    "usepgflibrary",
    "usepgfplotslibrary",
];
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
    check_source(source)?;
    compile(&find(env)?, source, &env.settings)
}

/// Everything but the source that changes the drawing. A refused source fails
/// here, so that nothing cached answers for it.
pub(super) fn cache_opts(source: &str, env: &DiagramEnv) -> Result<String, DiagramError> {
    check_source(source)?;
    Ok(opts(&find(env)?, &env.settings.tikz_cjk_font))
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
/// Refuses TikZ that could make TeX or dvisvgm open a file. The source comes
/// from whatever document was opened, and on Windows a file name such as
/// `//host/share` contacts that host and offers it the user's credentials.
///
/// This reads the source as text, without expanding it, so it errs towards
/// refusing: comments count, and so does a command that only looks harmful.
fn check_source(source: &str) -> Result<(), DiagramError> {
    // `^^5c` is a backslash, so any command could be hidden behind it.
    if source.contains("^^")
        || names_a_host(source)
        || has_forbidden_command(source)
        || has_file_option(source)
    {
        return Err(DiagramError::Failed {
            message: REFUSED.into(),
        });
    }
    Ok(())
}

/// `//host`, or `\\host\share`.
fn names_a_host(source: &str) -> bool {
    let in_host = |c: char| c.is_alphanumeric() || "._-?$".contains(c);
    let slashes = source.match_indices("//").any(|(at, _)| {
        let next = source[at + 2..].chars().next();
        next.is_some_and(|c| in_host(c) || c == '[')
    });
    // A lone `\\` is a line break; a path goes on with a single backslash.
    let backslashes = source.match_indices(r"\\").any(|(at, _)| {
        let rest = &source[at + 2..];
        let share = rest.trim_start_matches(in_host);
        share.len() < rest.len()
            && share
                .strip_prefix('\\')
                .is_some_and(|share| share.starts_with(|c: char| c.is_alphanumeric()))
    });
    slashes || backslashes
}

fn has_forbidden_command(source: &str) -> bool {
    let mut rest = source;
    while let Some(at) = rest.find('\\') {
        rest = &rest[at + 1..];
        let end = rest
            .find(|c: char| !c.is_ascii_alphabetic())
            .unwrap_or(rest.len());
        if end == 0 {
            // A control symbol such as `\\` takes the next character with it.
            let mut chars = rest.chars();
            chars.next();
            rest = chars.as_str();
            continue;
        }
        let (name, after) = rest.split_at(end);
        rest = after;
        if FORBIDDEN_COMMANDS.contains(&name)
            || (LOADERS.contains(&name) && !loads_a_bare_name(name, after))
            || (name == "begin" && begins_a_file_command(after))
        {
            return true;
        }
    }
    false
}

/// `\begin{input}` runs `\input`.
fn begins_a_file_command(after: &str) -> bool {
    skip_blank(after)
        .strip_prefix('{')
        .and_then(|group| group.split_once('}'))
        .is_some_and(|(name, _)| {
            let name = name.trim().trim_start_matches('@').trim_end_matches('*');
            name == "filecontents" || FORBIDDEN_COMMANDS.contains(&name)
        })
}

/// Whether the argument of a loading command is written out and is no path.
fn loads_a_bare_name(command: &str, after: &str) -> bool {
    let bare = |name: &str| !name.contains(['/', '\\', ':']);
    let mut rest = skip_blank(after);
    if let Some((inside, after)) = group(rest, '[', ']') {
        // `\usetikzlibrary[...]` names libraries; elsewhere these are options.
        if command.starts_with("use") && command.ends_with("library") {
            return bare(inside);
        }
        rest = skip_blank(after);
    }
    group(rest, '{', '}').is_some_and(|(name, _)| bare(name))
}

/// A `table`, `file` or `graphics` plot option that names a file. Only `table`
/// also takes data written out in place, which has several lines or rows.
fn has_file_option(source: &str) -> bool {
    ["table", "file", "graphics"].iter().any(|word| {
        source.match_indices(word).any(|(at, _)| {
            let before = source[..at].chars().next_back();
            let after = &source[at + word.len()..];
            if before.is_some_and(|c| c.is_alphabetic() || c == '\\')
                || after.starts_with(|c: char| c.is_alphabetic())
            {
                return false;
            }
            let mut rest = skip_blank(after);
            if let Some((_, after)) = group(rest, '[', ']') {
                rest = skip_blank(after);
            }
            if let Some(name) = rest.strip_prefix('\\') {
                // A macro holding the name; `\\` only ends a line of text.
                return name.starts_with(|c: char| c.is_ascii_alphabetic());
            }
            group(rest, '{', '}').is_some_and(|(data, _)| {
                let data = data.trim();
                *word != "table" || (!data.contains('\n') && !data.contains(r"\\"))
            })
        })
    })
}

/// Skips spaces, line ends and comments.
fn skip_blank(mut text: &str) -> &str {
    loop {
        text = text.trim_start();
        let Some(comment) = text.strip_prefix('%') else {
            return text;
        };
        text = comment.split_once('\n').map_or("", |(_, rest)| rest);
    }
}

/// What is between `open` at the start of `text` and its matching `close`, and
/// what follows. A group that never closes runs to the end.
fn group(text: &str, open: char, close: char) -> Option<(&str, &str)> {
    let inner = text.strip_prefix(open)?;
    let mut depth = 0usize;
    let mut braces = 0usize;
    for (at, c) in inner.char_indices() {
        // A `]` inside braces does not end an option list.
        if close == ']' && c == '{' {
            braces += 1;
        } else if close == ']' && c == '}' {
            braces = braces.saturating_sub(1);
        } else if c == open {
            depth += 1;
        } else if c == close && braces == 0 {
            if depth == 0 {
                return Some((&inner[..at], &inner[at + c.len_utf8()..]));
            }
            depth -= 1;
        }
    }
    Some((inner, ""))
}

/// A TeX or dvisvgm command that may only touch files below its own directory:
/// TeX Live reads `openin_any`, MiKTeX the variables named after its settings.
fn restricted(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.env("openin_any", "p").env("openout_any", "p");
    // The second spelling outranks a value in the user's miktex.ini.
    for prefix in ["MIKTEX_CORE_", "MIKTEX_MIKTEX_CORE_"] {
        for setting in ["ALLOWUNSAFEINPUTFILES", "ALLOWUNSAFEOUTPUTFILES"] {
            cmd.env(format!("{prefix}{setting}"), "0");
        }
    }
    cmd
}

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

    let mut tex = restricted(&tools.tex);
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

    let mut dvisvgm = restricted(&tools.dvisvgm);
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
    let mut cmd = restricted(tex);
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
                "if \"%~1\"==\"--version\" (echo %openin_any% %openout_any%> \"%~dp0version.env\" & type \"%~dp0version.txt\" 2>nul & exit /b 0)",
                "echo %openin_any% %openout_any%> \"%~dp0%~n0.env\"",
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
                "echo %openin_any% %openout_any%> \"%~dp0dvisvgm.env\"",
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

    const REFUSED: &str = "TikZ 原始碼含不允許的檔案存取指令";

    fn refused() -> DiagramError {
        DiagramError::Failed {
            message: REFUSED.into(),
        }
    }

    #[test]
    fn source_that_names_files_is_refused() {
        for source in [
            r"\input{//attacker/share/x}",
            r"\input {secret}",
            r"\input\jobname",
            r"\include{x}",
            r"\InputIfFileExists{x}{}{}",
            r"\IfFileExists{x}{}{}",
            r"\openin1=x",
            r"\openout1=x",
            r"\read1 to \x",
            r"\readline1 to \x",
            r"\node{\includegraphics[width=1cm]{a.png}};",
            r"\pgfplotstableread{a.dat}\t",
            r"\pgfplotstabletypeset{a.dat}",
            r"\pgfimage{a}",
            r"\pgfdeclareimage{a}{b}",
            r"\usepackage{../evil}",
            r"\usepackage{C:/evil}",
            r"\usepackage [x] {dir\evil}",
            "\\usepackage% why\n{a/b}",
            r"\usepackage\name",
            r"\RequirePackage{a/b}",
            r"\usetikzlibrary{a/b}",
            r"\usetikzlibrary[a/b]",
            r"\usepgfplotslibrary{a/b}",
            r"\catcode`\|=0",
            r"\csname input\endcsname{x}",
            r"\string\x",
            r"^^5cinput{x}",
            r"\scantokens{x}",
            r"\makeatletter\@input{x}",
            r"\ExplSyntaxOn",
            r"\begin{input}{x}\end{input}",
            r"\begin {@@input}x",
            r"\begin{filecontents}{x}\end{filecontents}",
            r"\font\f=x",
            r"\special{psfile=x}",
            r"\XeTeXpicfile x",
            r"\XeTeXpdffile x",
            r"\message{\filesize{x}}",
            r"\addplot table {a.dat};",
            r"\addplot table[col sep=comma] {C:/Users/me/a.csv};",
            "\\addplot table [x={a}]\n  {a.dat};",
            r"\addplot table {\name};",
            r"\addplot table \name;",
            r"\addplot3 file {a.dat};",
            "\\draw plot file {my\ndata.dat};",
            "\\addplot graphics {my\npicture.png};",
            r"\pgfplotxyfile{a.dat}",
            r"\pgfplotxyzfile{a.dat}",
            r"\message{\pdffilesize{x}}",
            r"\message{\pdffiledump length 9{x}}",
            r"\import{dir/}{x}",
            r"\subimport{dir}{x}",
            r"\CatchFileDef\x{x}{}",
            r"\draw plot[smooth] file {a.table};",
            r"\addplot graphics[xmin=0] {a.png};",
            r"\node{//host/share};",
            r"\node{//192.168.0.1/x};",
            r"\node{//?/UNC/host/x};",
            r"\node{\\host\share\x};",
            r"\node{\\?\UNC\host};",
        ] {
            assert_eq!(check_source(source), Err(refused()), "{source}");
            // In the preamble as much as in the body.
            let whole = format!("{source}\n{PICTURE}");
            assert_eq!(check_source(&whole), Err(refused()), "{whole}");
        }
    }

    #[test]
    fn ordinary_tikz_is_allowed() {
        for source in [
            PICTURE,
            "\\usetikzlibrary{arrows.meta, positioning,\n  shapes.geometric}\n\\usepackage{pgfplots}\n\\usepackage[margin={1pt}]{geometry}\n\\usepgfplotslibrary{groupplots}",
            r"\node[align=center, font=\small] {first\\second\\third \\ last \\textbf{x}};",
            r"\coordinate (m) at ($(a)!0.5!(b)$); \node at (m) {$x^2$ and/or \fontsize{8}{9}\selectfont y};",
            "\\addplot table {\n  x y\n  0 1\n};",
            r"\addplot table[row sep=crcr] {x y\\ 0 1\\};",
            r"\node {table}; \node {a file}; \node {inputs, reading, portable {x}};",
            r"\newcommand\readme{x}\readme",
        ] {
            assert_eq!(check_source(source), Ok(()), "{source}");
        }
    }

    /// No TeX is set up here, so this answer can only come from before any
    /// tool is looked for.
    #[test]
    fn refused_source_reaches_no_tool() {
        let env = DiagramEnv {
            settings: Settings::default(),
            doc_dir: std::env::temp_dir(),
            cache: Cache::new(None),
        };
        let source = r"\input{//attacker/share/x}";
        assert_eq!(render_tikz(source, &env), Err(refused()));
        assert_eq!(render_job(&job(source), &env), Err(refused()));
    }

    #[test]
    fn tex_commands_carry_the_file_restrictions() {
        let cmd = restricted(Path::new("xelatex"));
        let envs: Vec<_> = cmd
            .get_envs()
            .map(|(k, v)| (k.to_str().unwrap(), v.unwrap().to_str().unwrap()))
            .collect();
        for wanted in [
            ("openin_any", "p"),
            ("openout_any", "p"),
            ("MIKTEX_CORE_ALLOWUNSAFEINPUTFILES", "0"),
            ("MIKTEX_CORE_ALLOWUNSAFEOUTPUTFILES", "0"),
            ("MIKTEX_MIKTEX_CORE_ALLOWUNSAFEINPUTFILES", "0"),
            ("MIKTEX_MIKTEX_CORE_ALLOWUNSAFEOUTPUTFILES", "0"),
        ] {
            assert!(envs.contains(&wanted), "{wanted:?} not in {envs:?}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn every_tool_run_is_restricted() {
        let fake = Fake::new();
        fake.draw(Engine::Xelatex).unwrap();
        for seen in ["version.env", "xelatex.env", "dvisvgm.env"] {
            assert_eq!(fake.read(seen).trim(), "p p", "{seen}");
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
