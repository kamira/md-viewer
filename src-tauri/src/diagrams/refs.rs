//! PlantUML and D2 run on any opened document without asking, so a source that
//! names a file on another machine is refused before the tool sees it: on
//! Windows, merely looking at `\\host\share` offers the host the user's
//! credentials.
//!
//! **Best effort.** Only the diagram's own text is read, and PlantUML's
//! preprocessor can put a path together in ways this does not follow.

use super::DiagramError;

/// Checks `!include…`, `!import`, `!theme … from`, `<img:…>` and `%load_json`,
/// and the values other preprocessor lines set.
pub fn check_plantuml(source: &str) -> Result<(), DiagramError> {
    for line in source.lines() {
        // Lowercasing ASCII keeps every byte where it was. Directives are
        // looked for anywhere, so that no comment before one hides it.
        let lower = line.to_ascii_lowercase();
        let after = |word: &'static str| {
            lower
                .match_indices(word)
                .map(move |(at, _)| &line[at + word.len()..])
        };

        for rest in after("!include").chain(after("!import")) {
            // `url`, `sub`, `def`, `_once`, `_many`
            let rest = rest.trim_start_matches(|c: char| c.is_ascii_alphabetic() || c == '_');
            check_path(unwrap(rest))?;
        }
        for rest in after("!theme") {
            let lower = rest.to_ascii_lowercase();
            if let Some(at) = lower.find(" from ") {
                check_path(unwrap(&rest[at + " from ".len()..]))?;
            }
        }
        for rest in after("<img:") {
            check_path(unwrap(rest.split(['>', '{']).next().unwrap_or_default()))?;
        }
        for rest in after("%load_json(") {
            let rest = rest.trim_start();
            let argument = match rest.strip_prefix('"') {
                Some(quoted) => quoted.split('"').next(),
                None => rest.split([',', ')']).next(),
            };
            check_path(argument.unwrap_or_default().trim())?;
        }

        // A value set here can reach an include by name. Web addresses are
        // left alone, as links are often kept this way.
        if line.trim_start().starts_with('!') {
            let words = line.split(|c: char| c.is_whitespace() || "=(),\"".contains(c));
            for word in words {
                if word.len() > 2 && (starts_network_path(word) || is_file_url(word)) {
                    return Err(refuse(word));
                }
            }
        }
    }
    Ok(())
}

/// Checks every `@path`, which is how D2 imports.
pub fn check_d2(source: &str) -> Result<(), DiagramError> {
    for (at, _) in source.match_indices('@') {
        let rest = source[at + 1..].trim_start_matches([' ', '\t']);
        let path = match rest.chars().next() {
            Some(quote @ ('"' | '\'')) => rest[1..].split([quote, '\n']).next(),
            _ => rest.split(|c: char| c.is_whitespace() || c == ';').next(),
        }
        .unwrap_or_default();
        // D2 reads backslash escapes and `${…}`, so neither may spell a path.
        if is_remote(path) || path.contains(['\\', '$']) {
            return Err(refuse(path));
        }
    }
    Ok(())
}

/// The path of a PlantUML directive, without its quotes or angle brackets.
fn unwrap(rest: &str) -> &str {
    rest.trim().trim_matches(['"', '<', '>'])
}

/// Refuses a remote PlantUML path, and one that is only put together when the
/// preprocessor runs.
fn check_path(path: &str) -> Result<(), DiagramError> {
    if is_remote(path) || path.contains(['$', '%']) || path.ends_with('\\') {
        Err(refuse(path))
    } else {
        Ok(())
    }
}

/// `//host`, `\\host`, `\\?\` and `\\.\`, with either slash.
fn starts_network_path(path: &str) -> bool {
    let mut start = path.chars().take(2);
    start.by_ref().filter(|c| matches!(c, '/' | '\\')).count() == 2
}

fn is_file_url(path: &str) -> bool {
    path.get(..5)
        .is_some_and(|scheme| scheme.eq_ignore_ascii_case("file:"))
}

fn is_remote(path: &str) -> bool {
    starts_network_path(path) || is_file_url(path) || path.contains("://")
}

fn refuse(path: &str) -> DiagramError {
    DiagramError::Failed {
        message: format!("不允許的引用路徑：{path}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn refused(result: Result<(), DiagramError>, path: &str) {
        assert_eq!(
            result,
            Err(DiagramError::Failed {
                message: format!("不允許的引用路徑：{path}")
            }),
            "{path}"
        );
    }

    const REMOTE: [&str; 9] = [
        r"\\server\share\a",
        "//server/share/a",
        r"\/server/a",
        r"\\?\C:\a",
        r"\\.\pipe\a",
        "file:////server/a",
        "FILE://server/a",
        "http://host/a",
        "https://host/a",
    ];

    #[test]
    fn plantuml_refuses_each_remote_form_in_each_directive() {
        for path in REMOTE {
            for line in [
                format!("!include {path}"),
                format!("  !include_once \"{path}\""),
                format!("!include_many {path}"),
                format!("!includesub {path}!PART"),
                format!("!includedef {path}"),
                format!("!includeurl {path}"),
                format!("!INCLUDE <{path}>"),
                format!("!import {path}"),
                format!("!theme x from {path}"),
                format!("/' c '/ !include {path}"),
                format!("note: <img:{path}>"),
                format!("!$d = %load_json(\"{path}\")"),
            ] {
                let shown = if line.starts_with("!includesub") {
                    format!("{path}!PART")
                } else {
                    path.to_string()
                };
                refused(check_plantuml(&format!("A -> B\n{line}\n")), &shown);
            }
        }
    }

    // Such a value can reach an include by name, as in `!include P`.
    #[test]
    fn plantuml_refuses_network_paths_set_as_values() {
        for path in REMOTE.iter().filter(|p| !p.starts_with("http")) {
            for line in [format!("!$p = \"{path}\""), format!("!define P {path}")] {
                refused(check_plantuml(&line), path);
            }
        }
        assert_eq!(check_plantuml("!$link = \"https://example.com\""), Ok(()));
    }

    // A path the preprocessor puts together cannot be read here.
    #[test]
    fn plantuml_refuses_computed_include_paths() {
        for (line, path) in [
            ("!include $p", "$p"),
            ("!include %chr(47)/h/a", "%chr(47)/h/a"),
            ("!import $dir/a.zip", "$dir/a.zip"),
            ("!theme x from $p", "$p"),
            ("!include \\", "\\"),
        ] {
            refused(check_plantuml(line), path);
        }
    }

    #[test]
    fn plantuml_keeps_local_includes_and_ordinary_text() {
        for source in [
            "!include a.puml",
            "!include ../共用/b.puml!0",
            "!include C:\\docs\\a.puml",
            "!include <C4/C4_Context>",
            "!theme plain",
            "!theme x from themes",
            "!import a.zip",
            "A -> B : //slanted//\nA -> B : [[https://example.com link]]",
            "' see http://example.com\nA -> B : $x %d",
            "!$name = \"Ann\"",
        ] {
            assert_eq!(check_plantuml(source), Ok(()), "{source}");
        }
    }

    #[test]
    fn d2_refuses_each_remote_form_in_each_import() {
        for path in REMOTE {
            for line in [
                format!("x: @\"{path}\""),
                format!("...@'{path}'"),
                format!("x: {{ ...@ \"{path}\" }}"),
            ] {
                refused(check_d2(&format!("a -> b\n{line}\n")), path);
            }
        }
        for path in ["//server/a", r"\\server\a", "https://host/a"] {
            refused(check_d2(&format!("...@{path}")), path);
        }
    }

    // D2 reads backslash escapes, so `\/\/host` is `//host`.
    #[test]
    fn d2_refuses_escaped_and_computed_import_paths() {
        for path in [r"\/\/server/a", r"/\/server/a", "${p}", r"a\u002fb"] {
            refused(check_d2(&format!("...@{path}")), path);
        }
    }

    #[test]
    fn d2_keeps_local_imports_and_ordinary_text() {
        for source in [
            "...@shared",
            "x: @\"../共用/a.d2\"",
            "x: bob@example.com",
            "x: {link: https://example.com}",
            "x: //",
        ] {
            assert_eq!(check_d2(source), Ok(()), "{source}");
        }
    }
}
