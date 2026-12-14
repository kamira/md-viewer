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
const REFUSED: &str = "TikZ 原始碼含不允許的指令：";

// Everything a document may use. A control sequence that is neither listed here
// nor a variable is refused.

/// Drawing commands. `\begin` and `\end` only with [`ENVIRONMENTS`].
const COMMANDS: [&str; 19] = [
    "begin",
    "end",
    "draw",
    "fill",
    "filldraw",
    "path",
    "node",
    "coordinate",
    "shade",
    "shadedraw",
    "clip",
    "foreach",
    "matrix",
    "tikzset",
    "usetikzlibrary",
    "pgfplotsset",
    "addplot",
    "legend",
    "pgfmathsetmacro",
];
/// What labels are written with. None reads anything.
const TEXT_COMMANDS: &[&str] = &[
    "textbf",
    "textit",
    "emph",
    "textrm",
    "textsf",
    "texttt",
    "textcolor",
    "color",
    "text",
    "scriptsize",
    "Large",
    "rmfamily",
    "sffamily",
    "ttfamily",
    "centering",
    "newline",
    "quad",
    "qquad",
];
/// Text commands that only set the type, which an option value may also hold.
const SIZE_COMMANDS: [&str; 7] = [
    "tiny",
    "footnotesize",
    "small",
    "normalsize",
    "large",
    "bfseries",
    "itshape",
];
/// Math, which an option value may also hold between `$`.
const MATH_COMMANDS: &[&str] = &[
    "mathrm",
    "mathbf",
    "mathit",
    "mathcal",
    "frac",
    "sqrt",
    "sum",
    "prod",
    "int",
    "lim",
    "sin",
    "cos",
    "tan",
    "log",
    "ln",
    "exp",
    "min",
    "max",
    "infty",
    "partial",
    "nabla",
    "cdot",
    "times",
    "div",
    "pm",
    "mp",
    "leq",
    "le",
    "geq",
    "ge",
    "neq",
    "ne",
    "approx",
    "equiv",
    "sim",
    "to",
    "rightarrow",
    "leftarrow",
    "leftrightarrow",
    "Rightarrow",
    "Leftarrow",
    "Leftrightarrow",
    "mapsto",
    "in",
    "notin",
    "subset",
    "cup",
    "cap",
    "forall",
    "exists",
    "ldots",
    "cdots",
    "dots",
    "vec",
    "hat",
    "bar",
    "tilde",
    "dot",
    "ddot",
    "overline",
    "underline",
    "left",
    "right",
    "circ",
    "angle",
    "perp",
    "parallel",
    "prime",
    "ast",
    "star",
    "bullet",
    // Greek.
    "alpha",
    "beta",
    "gamma",
    "delta",
    "epsilon",
    "varepsilon",
    "zeta",
    "eta",
    "theta",
    "vartheta",
    "iota",
    "kappa",
    "lambda",
    "mu",
    "nu",
    "xi",
    "pi",
    "varpi",
    "rho",
    "varrho",
    "sigma",
    "varsigma",
    "tau",
    "upsilon",
    "phi",
    "varphi",
    "chi",
    "psi",
    "omega",
    "Gamma",
    "Delta",
    "Theta",
    "Lambda",
    "Xi",
    "Pi",
    "Sigma",
    "Upsilon",
    "Phi",
    "Psi",
    "Omega",
];
/// The only names a `\foreach` or `\pgfmathsetmacro` variable may have: letters
/// that LaTeX and TikZ give no command worth taking back.
const VARIABLES: [&str; 14] = [
    "x", "y", "z", "n", "m", "p", "q", "s", "a", "e", "f", "g", "h", "w",
];
/// The variables that need no binding: TikZ sets them in `plot` and `let`.
const BUILT_IN_VARIABLES: [&str; 4] = ["x", "y", "n", "p"];
/// The only characters that may follow a backslash besides letters.
const SYMBOLS: &str = "\\,;!{}$&";
const ENVIRONMENTS: [&str; 4] = ["tikzpicture", "scope", "axis", "pgfonlayer"];
/// Option keys that read a file or write one, and pics, whose braces hold keys.
/// Refused wherever the word stands.
const REFUSED_WORDS: [&str; 7] = [
    "table", "file", "image", "graphics", "external", "pic", "pics",
];
/// What `plot file` reads with. TikZ expands macros while it reads a path, so
/// variables could spell those words where [`check_source`] cannot see them.
const NO_PLOT_FILES: &str = "\\def\\pgfplotxyfile#1{}\n\\def\\pgfplotxyzfile#1{}\n";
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
/// Lets through only TikZ made of known commands.
///
/// **Best effort, not a security boundary.** TeX is a whole programming language
/// and this does not expand it, so it cannot show that a source is harmless.
/// The boundary is the user's consent: [`render_job`](super::render_job) runs no
/// TikZ without it. This scanner and the `openin_any=p` of [`restricted`] are
/// further defence, because the source comes from whatever document was opened,
/// and on Windows a file name such as `//host/share` contacts that host and
/// offers it the user's credentials.
///
/// The source is read as TeX would split it. So that little can be put together
/// while TeX runs, variables have fixed names and plain values, and where
/// options are read a macro may only set the type or write math.
fn check_source(source: &str) -> Result<(), DiagramError> {
    let mut bound: Vec<&str> = Vec::new();
    // The brackets and braces that are open: `[`, `{`, or `o` for the braces
    // that hold the options of `\tikzset` or `\pgfplotsset`.
    let mut open: Vec<char> = Vec::new();
    let mut options_follow = false;
    // Up to here the text is plain coordinate math within options.
    let mut math_end = 0;
    // Up to here it is a `$...$` formula that is an option's value.
    let mut formula_end = 0;
    // Up to here it is the head of a loop, where `/\` separates variables.
    let mut head_end = 0;
    let mut at = 0;
    while let Some(next) = source[at..].chars().next() {
        let rest = &source[at..];
        // A comment hides what follows from a reader, `^^5c` is a backslash, and
        // a `#1` left empty joins what stands on either side of it.
        for token in ["%", "^^", "#"] {
            if rest.starts_with(token) {
                return Err(refused(token));
            }
        }
        if rest.starts_with("//") {
            return Err(refused("//"));
        }
        // What follows could supply the second slash of a host name.
        if rest.starts_with("/{") || (rest.starts_with(r"/\") && at >= head_end) {
            return Err(refused("/"));
        }
        let in_options = open.iter().any(|&c| c == '[' || c == 'o');
        if let Some(after) = rest.strip_prefix('\\') {
            let (name, after) = split_letters(after);
            let token = &rest[..1 + name.len()];
            let admitted = (at < math_end && VARIABLES.contains(&name))
                || (at < formula_end && MATH_COMMANDS.contains(&name))
                || (SIZE_COMMANDS.contains(&name) && starts_value(&source[..at]));
            if in_options && !admitted {
                // A symbol is named with its character.
                let length = token.len() + usize::from(name.is_empty());
                return Err(refused(rest.get(..length).unwrap_or(token)));
            }
            if name.is_empty() {
                match after.chars().next() {
                    Some(symbol) if SYMBOLS.contains(symbol) => at += 1 + symbol.len_utf8(),
                    other => return Err(refused(&format!("\\{}", other.unwrap_or(' ')))),
                }
                continue;
            }
            match name {
                "begin" | "end" => check_environment(token, after)?,
                "usetikzlibrary" if !names_libraries(after) => return Err(refused(token)),
                "addplot" if !plots_in_place(after) => return Err(refused(token)),
                "tikzset" | "pgfplotsset" => {
                    if !after.trim_start().starts_with('{') {
                        return Err(refused(token));
                    }
                    options_follow = true;
                }
                "usetikzlibrary" => options_follow = after.trim_start().starts_with('{'),
                "foreach" => {
                    let (names, list) = loop_variables(after)?;
                    bound.extend(names);
                    head_end = source.len() - list.len();
                }
                "pgfmathsetmacro" => bound.push(math_variable(after, &bound)?),
                _ => {}
            }
            let variable = VARIABLES.contains(&name)
                && (BUILT_IN_VARIABLES.contains(&name) || bound.contains(&name));
            if !variable && !is_command(name) {
                return Err(refused(token));
            }
            at += token.len();
            continue;
        }
        let (word, after) = split_letters(rest);
        if !word.is_empty() {
            if REFUSED_WORDS.contains(&word) || (word == "plot" && hides_plot_source(after)) {
                return Err(refused(word));
            }
            // TikZ also loops without the backslash: `\draw foreach \x in`.
            if word == "foreach" && after.trim_start().starts_with(['\\', '[']) {
                let (names, list) = loop_variables(after)?;
                bound.extend(names);
                head_end = source.len() - list.len();
            }
            at += word.len();
            continue;
        }
        match next {
            '[' => open.push('['),
            '{' => open.push(if std::mem::take(&mut options_follow) {
                'o'
            } else {
                '{'
            }),
            // Inside braces a `]` closes nothing.
            ']' if open.last() == Some(&'[') => {
                open.pop();
            }
            '}' => while open.pop() == Some('[') {},
            '$' if in_options && starts_value(&source[..at]) => {
                formula_end = formula(rest).map_or(formula_end, |length| at + length);
            }
            '(' if in_options && at >= math_end => {
                math_end = coordinate_math(rest).map_or(math_end, |length| at + length);
            }
            _ => {}
        }
        at += next.len_utf8();
    }
    Ok(())
}

/// Whether an option value starts after `before`: only spaces, braces and type
/// commands follow the `=`.
fn starts_value(before: &str) -> bool {
    let mut before = before;
    loop {
        before = before.trim_end();
        if let Some(rest) = before.strip_suffix('{') {
            before = rest;
            continue;
        }
        let rest = before.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        match rest.strip_suffix('\\') {
            Some(shorter) if SIZE_COMMANDS.contains(&&before[rest.len()..]) => before = shorter,
            _ => return before.ends_with('='),
        }
    }
}

/// Where the `$...$` at the start of `text` closes, if nothing in it could end
/// the value and start a key.
fn formula(text: &str) -> Option<usize> {
    let (inside, _) = text.strip_prefix('$')?.split_once('$')?;
    (!inside.contains([',', '=', '[', ']'])).then_some(inside.len() + 1)
}

fn refused(token: &str) -> DiagramError {
    DiagramError::Failed {
        message: format!("{REFUSED}{token}"),
    }
}

/// The ASCII letters at the start of `text`, and what follows them.
fn split_letters(text: &str) -> (&str, &str) {
    let end = text
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(text.len());
    text.split_at(end)
}

fn is_command(name: &str) -> bool {
    [&COMMANDS[..], TEXT_COMMANDS, &SIZE_COMMANDS, MATH_COMMANDS]
        .iter()
        .any(|list| list.contains(&name))
}

/// The variable written at the start of `text`, and what follows it.
fn variable(text: &str) -> Option<Result<(&str, &str), DiagramError>> {
    let (name, after) = split_letters(text.strip_prefix('\\')?);
    Some(if VARIABLES.contains(&name) {
        Ok((name, after))
    } else {
        Err(refused(&format!("\\{name}")))
    })
}

/// The variables of `\foreach`, whose list must be written out with plain
/// values, and what follows them. `after` is what follows the word.
fn loop_variables(after: &str) -> Result<(Vec<&str>, &str), DiagramError> {
    let malformed = || refused(r"\foreach");
    let mut rest = skip_options(after);
    let mut names = Vec::new();
    loop {
        let (name, after) = variable(rest).ok_or_else(malformed)??;
        names.push(name);
        rest = after.trim_start();
        match rest.strip_prefix('/') {
            Some(after) => rest = after.trim_start(),
            None => break,
        }
    }
    let head_rest = rest;
    let rest = skip_options(rest)
        .strip_prefix("in")
        .ok_or_else(malformed)?;
    let list = rest.trim_start().strip_prefix('{').ok_or_else(malformed)?;
    let (list, _) = list.split_once('}').ok_or_else(malformed)?;
    check_list(list, names.len())?;
    Ok((names, head_rest))
}

/// Each item holds one value for each variable, separated by `/`. A value is one
/// number or word, so it can neither be part of a path nor spell several words.
fn check_list(list: &str, variables: usize) -> Result<(), DiagramError> {
    let plain = |value: &str| {
        !value.is_empty()
            && value
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || ".+-".contains(c))
    };
    for item in list.split(',').map(str::trim) {
        let mut values = item.split('/');
        let fits = item == "..." || values.clone().count() == variables;
        if !fits || !values.all(plain) {
            return Err(refused(item));
        }
    }
    Ok(())
}

/// The variable `\pgfmathsetmacro` defines, whose value must be arithmetic: a
/// number, whatever the variables in it hold. `after` follows the command.
fn math_variable<'a>(after: &'a str, bound: &[&str]) -> Result<&'a str, DiagramError> {
    let malformed = || refused(r"\pgfmathsetmacro");
    let target = after.trim_start();
    let braced = target.strip_prefix('{');
    let (name, rest) = variable(braced.unwrap_or(target).trim_start()).ok_or_else(malformed)??;
    let rest = match braced {
        Some(_) => rest.trim_start().strip_prefix('}').ok_or_else(malformed)?,
        None => rest,
    };
    let expression = rest.trim_start().strip_prefix('{').ok_or_else(malformed)?;
    let mut at = 0;
    while let Some(next) = expression[at..].chars().next() {
        if next == '}' {
            return Ok(name);
        }
        if next == '\\' {
            let (used, _) = split_letters(&expression[at + 1..]);
            let known = VARIABLES.contains(&used)
                && (BUILT_IN_VARIABLES.contains(&used) || bound.contains(&used));
            if !known {
                return Err(refused(&format!("\\{used}")));
            }
            at += 1 + used.len();
            continue;
        }
        if !(next.is_ascii_alphanumeric()
            || next.is_whitespace()
            || "+-*/^.,()!<>=?:".contains(next))
        {
            return Err(refused(&next.to_string()));
        }
        at += next.len_utf8();
    }
    Err(malformed())
}

/// How long the `(...)` at the start of `text` is, if it holds only coordinate
/// math: numbers, operators, variables and units.
fn coordinate_math(text: &str) -> Option<usize> {
    let (inside, _) = group(text, '(', ')')?;
    let mut rest = inside;
    while let Some(next) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix('\\') {
            let (name, after) = split_letters(after);
            if !VARIABLES.contains(&name) {
                return None;
            }
            rest = after;
            continue;
        }
        let (word, after) = split_letters(rest);
        if !word.is_empty() {
            if !["cm", "mm", "pt", "em", "ex"].contains(&word) {
                return None;
            }
            rest = after;
            continue;
        }
        if !(next.is_ascii_digit() || next.is_whitespace() || "+-*/.,:{}".contains(next)) {
            return None;
        }
        rest = &rest[next.len_utf8()..];
    }
    Some(inside.len() + 2)
}

/// `\begin` and `\end` take one of the environments, written out.
fn check_environment(command: &str, after: &str) -> Result<(), DiagramError> {
    match group(after.trim_start(), '{', '}') {
        Some((name, _)) if ENVIRONMENTS.contains(&name) => Ok(()),
        Some((name, _)) if name.chars().all(|c| c.is_ascii_alphabetic()) => {
            Err(refused(&format!("{command}{{{name}}}")))
        }
        _ => Err(refused(command)),
    }
}

/// Library names written out, none of them a path.
fn names_libraries(after: &str) -> bool {
    let after = after.trim_start();
    group(after, '{', '}')
        .or_else(|| group(after, '[', ']'))
        .is_some_and(|(names, _)| {
            names
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c.is_whitespace() || ".,_-".contains(c))
        })
}

/// Skips the `[...]` lists at the start of `text`.
fn skip_options(mut text: &str) -> &str {
    loop {
        text = text.trim_start();
        match group(text, '[', ']') {
            Some((_, after)) => text = after,
            None => return text,
        }
    }
}

/// Whether what follows `\addplot` is math or coordinates written there, and not
/// a word or macro that could turn out to read a file.
fn plots_in_place(after: &str) -> bool {
    let after = after.trim_start_matches(|c: char| c.is_whitespace() || "3+*".contains(c));
    let source = skip_options(after);
    let word = split_letters(source).0;
    // A refused word is let through here so that the refusal names it.
    source.starts_with(['{', '(', ';'])
        || ["coordinates", "expression"].contains(&word)
        || REFUSED_WORDS.contains(&word)
}

/// The same for TikZ's `plot`, a word that also occurs in ordinary labels: only a
/// macro, alone or after some letters, is refused.
fn hides_plot_source(after: &str) -> bool {
    let (_, rest) = split_letters(skip_options(after));
    rest.trim_start().starts_with('\\')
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

    let mut doc = split_tikz(source);
    doc.preamble.insert_str(0, NO_PLOT_FILES);

    let dir = tempfile::TempDir::new().map_err(failed)?;
    let document = wrap_tikz(&doc, cjk_font);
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
                tikz_allowed: true,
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
        // TikZ's own file reader is switched off ahead of everything.
        let mut doc = split_tikz(PICTURE);
        doc.preamble = "\\def\\pgfplotxyfile#1{}\n\\def\\pgfplotxyzfile#1{}\n".into();
        let wrapped = wrap_tikz(&doc, Some("Microsoft JhengHei"));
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

    fn refused(token: &str) -> DiagramError {
        DiagramError::Failed {
            message: format!("TikZ 原始碼含不允許的指令：{token}"),
        }
    }

    #[test]
    fn source_outside_the_allowlist_is_refused() {
        for (source, token) in [
            // The bypasses of the deny list.
            ("\\draw (0,0); //%\nattacker/share", "//"),
            (r"\draw (0,0); % why", "%"),
            (r"\UseName{input}{x}", r"\UseName"),
            (r"\def\n{input}\begin{\n}{x}", r"\def"),
            (r"\VerbatimInput{x}", r"\VerbatimInput"),
            (r"\includepdf{x}", r"\includepdf"),
            (r"\setmainfont[Path=x/]{f}", r"\setmainfont"),
            // Other ways to name a file or a host.
            (r"\input{x}", r"\input"),
            (r"^^5cinput{x}", "^^"),
            (r"\node{//host/share};", "//"),
            (r"\includegraphics{a.png}", r"\includegraphics"),
            (r"\csname input\endcsname", r"\csname"),
            (r"\usepackage{pgfplots}", r"\usepackage"),
            (r"\addplot table {a.dat};", "table"),
            (r"\addplot3 file {a.dat};", "file"),
            (r"\draw plot file {a};", "file"),
            (r"\addplot graphics {a.png};", "graphics"),
            (r"\tikzset{external/force remake};", "external"),
            (r"\usetikzlibrary{external}", "external"),
            (r"\node[path picture={\pgfimage{a}}]{};", r"\pgfimage"),
            (r"\tikzset{image/.style={}}", "image"),
            (r"\usetikzlibrary{a/b}", r"\usetikzlibrary"),
            (r"\usetikzlibrary\x", r"\usetikzlibrary"),
            // A plot source that is not written out.
            (r"\addplot \x le {a};", r"\addplot"),
            (r"\addplot fi \b {a};", r"\addplot"),
            (r"\draw plot \a le {a};", "plot"),
            (r"\draw plot[smooth] fi \b {a};", "plot"),
            // Environments.
            (r"\begin{filecontents}{x}", r"\begin{filecontents}"),
            (r"\end{document}", r"\end{document}"),
            (r"\begin{input}{x}", r"\begin{input}"),
            (r"\foreach \n in {input} {\begin{\n}{x}}", r"\begin"),
            // Symbols.
            (r"\ x", r"\ "),
            (r"\node{50\%};", r"\%"),
            (r"\@input{x}", r"\@"),
            // A variable exists from its binding on, and `def` is never one.
            (r"\node{\name}; \foreach \name in {a} {}", r"\name"),
            (r"\foreach \def in {a} {}", r"\def"),
            (r"\pgfmathsetmacro{\def}{1}", r"\def"),
        ] {
            assert_eq!(check_source(source), Err(refused(token)), "{source}");
        }
    }

    #[test]
    fn ordinary_tikz_and_pgfplots_are_allowed() {
        for source in [
            PICTURE,
            "\\usetikzlibrary{arrows.meta, positioning,\n  shapes.geometric}\n\\usetikzlibrary[calc]\n\\tikzset{box/.style={draw, rounded corners}}",
            r"\node[box, align=center] (a) {\small\textbf{中文}\\\textit{x} \emph{y} \footnotesize z};",
            r"\node at (a) {$\alpha\,\beta\; \Omega \{ \} \$ \& \! \frac{1}{2} \to \infty$ and/or a plot of it, for each one};",
            r"\fill (0,0) circle (1pt); \filldraw (1,0) rectangle (2,1); \shade (0,0) rectangle (1,1); \shadedraw (0,0) circle (1); \clip (0,0) rectangle (3,3);",
            r"\path (a) edge (b); \coordinate (c) at ($(a)!0.5!(b)$); \matrix[matrix of nodes] {a & b \\[2mm]};",
            r"\begin{scope}[shift={(1,0)}] \begin{pgfonlayer}{background} \draw (0,0) -- (1,1); \end{pgfonlayer} \end{scope}",
            r"\foreach \x in {0,...,5} \draw (\x,0) -- (\x,1);",
            r"\foreach \x in {-1.5, +2, a1} { \node at (\x,0) {$\x$}; }",
            r"\foreach \n/\a in {1/a,2/b} \node (\n) at (\n,0) {\a};",
            r"\draw (0,0) foreach \x in {1,2} { -- (\x,0) };",
            r"\foreach \x in {1,2} { \node[shift={(\x,{2*\x})}] at (0,0) {}; \draw[xshift=1cm] (\x cm,0) -- (1,1); }",
            r"\pgfmathsetmacro{\h}{2*pi + sin(30)^2} \pgfmathsetmacro\w{\h > 1 ? \h/2 : 1} \draw (0,0) circle (\h) circle (\w);",
            r"\draw let \p1=(a), \n1={veclen(\x1,\y1)} in (a) circle (\n1);",
            r"\draw[domain=0:2] plot (\x,{\x*\x}); \draw plot[smooth] coordinates {(0,0) (1,1)};",
            "\\begin{axis}[xlabel=$x$]\n\\addplot coordinates {(0,0) (1,1)};\n\\addplot+[mark=none] {x^2};\n\\addplot3 ({x},{x},{0});\n\\addplot expression[domain=0:1] {x};\n\\legend{a,b,c,d}\n\\end{axis}",
            r"\pgfplotsset{width=8cm}",
        ] {
            assert!(
                check_source(source).is_ok(),
                "{source}: {:?}",
                check_source(source)
            );
        }
    }

    #[test]
    fn variables_values_and_options_cannot_assemble_anything() {
        for (source, token) in [
            // A keyword or a host put together from pieces.
            (r"\node[gra\e phics=x] {};", r"\e"),
            (r"\foreach \e in {1} \node[gra\e phics=x] {};", r"\e"),
            (r"\foreach \s in {/} {}", "/"),
            (r"\s\s host", r"\s"),
            // Only the listed letters can be variables.
            (r"\foreach \input in {1} {}", r"\input"),
            (
                r"\foreach \pgfplotstableread in {1} {}",
                r"\pgfplotstableread",
            ),
            (r"\pgfmathsetmacro\input{1}", r"\input"),
            (r"\pgfmathsetmacro{\radius}{1}", r"\radius"),
            (r"\foreach \i in {1} {}", r"\i"),
            (r"\foreach \x/\end in {1/2} {}", r"\end"),
            (r"\node {\i};", r"\i"),
            // A variable exists from its binding on.
            (r"\node {\h};", r"\h"),
            // Lists are written out, and hold plain values.
            (r"\foreach \x in {1/a} {}", "1/a"),
            (r"\foreach \n/\a in {1//h} {}", "1//h"),
            (r"\foreach \n/\a in {1} {}", "1"),
            (r"\foreach \x in {1,,2} {}", ""),
            (r"\foreach \x in {C:y} {}", "C:y"),
            (r"\foreach \x in {a{b}} {}", "a{b"),
            (r"\foreach \x in {\input} {}", r"\input"),
            (r"\foreach \x in \y {}", r"\foreach"),
            (r"\foreach \x {}", r"\foreach"),
            (r"\draw foreach \s in {/} { };", "/"),
            (r"\path node foreach \s in {/} {};", "/"),
            // Expressions are arithmetic.
            (r#"\pgfmathsetmacro\h{"x"}"#, "\""),
            (r"\pgfmathsetmacro\h{{1}}", "{"),
            (r"\pgfmathsetmacro\h{\pi}", r"\pi"),
            (r"\pgfmathsetmacro\h 1", r"\pgfmathsetmacro"),
            // No macros where options are read.
            (r"\foreach \x [count=\n] in {1} {}", r"\n"),
            (r"\foreach \e in {1} \tikzset{gra\e phics}", r"\e"),
            (r"\foreach \e in {1} \pgfplotsset{ta\e ble}", r"\e"),
            (r"\tikzset\x", r"\tikzset"),
            // Neither a bracket in braces nor a stray parenthesis ends that.
            (r"\foreach \e in {1} \node[a={]}, gra\e phics] {};", r"\e"),
            (
                r"\foreach \e in {1} \node[a={(}, gra\e phics, b={)}] {};",
                r"\e",
            ),
        ] {
            assert_eq!(check_source(source), Err(refused(token)), "{source}");
        }
    }

    #[test]
    fn slashes_pics_and_spaced_values_are_refused() {
        for (source, token) in [
            // A host written around the check.
            (r"\node{//\z};", "//"),
            (r"\node{//{attacker}};", "//"),
            (r"\draw (0,0) // (1,1);", "//"),
            (r"\node{/{}/attacker};", "/"),
            (r"\node{/\z};", "/"),
            (r"\foreach [a=/{}] \x in {1} {}", "/"),
            // Pics hold option keys in braces.
            (r"\pic {angle=a--c--b};", r"\pic"),
            (r"\draw pic {x};", "pic"),
            (r"\path (0,0) pic[red] {x};", "pic"),
            (r"\tikzset{pics/a/.style={}}", "pics"),
            // Values that would spell several words.
            (r"\foreach \s in {ot gra} {}", "ot gra"),
            (r"\foreach \x/\y in {1 /2} {}", "1 /2"),
            ("\\foreach \\x in {a\nb} {}", "a\nb"),
        ] {
            assert_eq!(check_source(source), Err(refused(token)), "{source}");
        }
    }

    #[test]
    fn option_values_may_set_type_and_write_math() {
        for source in [
            r"\node[font=\small] {};",
            r"\node[font=\small\bfseries, draw] {};",
            r"\node[font = {\footnotesize \itshape}] {};",
            r"\tikzset{a/.style={font=\large}, b/.style={font=\normalsize\tiny}}",
            r"\node[label=$\alpha$] {};",
            r"\begin{axis}[xlabel={$t_\alpha$}, ylabel=$\frac{1}{2}$]\end{axis}",
            r"\foreach \n/\a in {1/a, 2/b} \node (\n) {\a};",
            r"\pgfmathsetmacro\h{4} \pgfmathsetmacro\w{\h/2}",
        ] {
            assert!(
                check_source(source).is_ok(),
                "{source}: {:?}",
                check_source(source)
            );
        }
        for (source, token) in [
            // Anywhere but at the start of a value, a macro could split a key.
            (r"\node[gra\small phics=x] {};", r"\small"),
            (r"\node[gra{\small phics}=x] {};", r"\small"),
            (r"\node[\small] {};", r"\small"),
            (r"\tikzset{gra\small phics}", r"\small"),
            (r"\node[x=$, gra\alpha phics=$] {};", r"\alpha"),
            (r"\node[label=\alpha] {};", r"\alpha"),
            // Nothing else is admitted this way.
            (r"\node[font=\input] {};", r"\input"),
            (r"\node[label=$\input{x}$] {};", r"\input"),
            (r"\foreach \e in {1} \node[font=\e] {};", r"\e"),
            (r"\foreach \e in {1} \node[label=$\e$] {};", r"\e"),
        ] {
            assert_eq!(check_source(source), Err(refused(token)), "{source}");
        }
    }

    /// A style argument is substituted into keys and values, so an empty one
    /// joins the halves of a word or the slashes of a host.
    #[test]
    fn parameters_are_refused() {
        let reviewed = "\\tikzset{k/.style={/pgfplots/plot gra#1phics={xmin=0,xmax=1,ymin=0,ymax=1},\n\
                        /pgfplots/plot gra#1phics/src=/#1/attacker/share/a.png}}\n\
                        \\begin{tikzpicture}\n\\begin{axis}\n\
                        \\addplot[k={}] coordinates {(0,0)};\n\
                        \\end{axis}\n\\end{tikzpicture}";
        for source in [
            reviewed,
            r"\tikzset{k/.style={gra#1phics}}",
            r"\tikzset{k/.style={a=/#1/x}}",
            r"\tikzset{box/.style={fill=#1}}",
        ] {
            assert_eq!(check_source(source), Err(refused("#")), "{source}");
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
            tikz_allowed: true,
        };
        let source = r"\input{x}";
        assert_eq!(render_tikz(source, &env), Err(refused(r"\input")));
        assert_eq!(render_job(&job(source), &env), Err(refused(r"\input")));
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
            tikz_allowed: true,
        };
        let svg = render_tikz("\\draw (0,0) -- (2,0) node[right] {中文};", &env).unwrap();
        assert!(svg.contains("<svg"), "{svg}");
        // The line itself, not only the letters, has to be there.
        assert!(svg.contains("stroke"), "{svg}");
    }

    /// The sample document shows every diagram language, and what it asks the
    /// backend to draw is accepted here.
    #[test]
    fn the_sample_document_renders() {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../samples");
        let markdown = fs::read_to_string(samples.join("showcase.md")).unwrap();
        let rendered = crate::render::render(
            &markdown,
            &crate::render::RenderCtx {
                doc_dir: samples,
                image_url_base: "http://mdimg.localhost/".into(),
            },
        );
        assert_eq!(rendered.frontend_diagrams, 5);
        assert_eq!(rendered.images.len(), 1);
        assert!(!rendered.html.contains("<script"));
        assert!(rendered.html.contains("<details>"));
        let kinds: Vec<String> = rendered
            .jobs
            .iter()
            .map(|job| format!("{:?}", job.kind))
            .collect();
        assert_eq!(kinds, ["Pikchr", "PlantUml", "D2", "Tikz"]);
        crate::diagrams::pikchr::render(&rendered.jobs[0].source).unwrap();
        check_source(&rendered.jobs[3].source).unwrap();
    }
}
