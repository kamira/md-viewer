//! What following a link to a file that is not Markdown may do with it.

use std::fs;
use std::path::{Component, Path, PathBuf, Prefix};

/// What opens with its program: documents, data, pictures, sound, video and
/// archives. A list of what is dangerous could never be complete on Windows.
const PASSIVE: &str = "md markdown mdown mkd txt log csv tsv json xml yaml yml toml pdf png jpg jpeg \
    gif webp bmp ico mp3 wav ogg mp4 webm mkv docx xlsx pptx odt ods odp zip 7z";

use crate::error::AppError;

#[derive(Debug, PartialEq, Eq)]
pub enum Action {
    /// Hand this file to its program.
    Open(PathBuf),
    /// Only show it, selected, in its folder.
    Reveal(PathBuf),
}

/// A full path on a drive letter: no network share and no `\\?\` or `\\.\` form.
fn is_local(path: &Path) -> bool {
    if cfg!(windows) {
        let disk = matches!(
            path.components().next(),
            Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_))
        );
        disk && path.has_root()
    } else {
        path.is_absolute()
    }
}

/// Takes off the `\\?\` that `canonicalize` puts before a drive letter. A
/// network path keeps it.
fn plain(path: PathBuf) -> PathBuf {
    match path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(rest) if rest.as_bytes().get(1) == Some(&b':') => PathBuf::from(rest),
        _ => path,
    }
}

fn is_passive(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // A `:` names an alternate data stream.
    !name.contains(':')
        && name.rsplit_once('.').is_some_and(|(_, ext)| {
            PASSIVE
                .split_whitespace()
                .any(|known| known.eq_ignore_ascii_case(ext))
        })
}

/// Decides for the file at `path`. The one to open is returned by its real
/// name, extension included, so that the shell has nothing to guess.
pub fn action_for(path: &Path) -> Result<Action, AppError> {
    // Before anything touches it: looking at `\\host\…` contacts the host.
    if !is_local(path) {
        return Err(AppError::NotLocal);
    }
    let missing = |_| AppError::NotFound {
        path: path.display().to_string(),
    };
    let own = fs::symlink_metadata(path).map_err(missing)?;
    if own.is_symlink() {
        return Ok(Action::Reveal(path.to_path_buf()));
    }
    let real = plain(fs::canonicalize(path).map_err(missing)?);
    // A linked folder on the way may lead off the machine.
    if !is_local(&real) {
        return Err(AppError::NotLocal);
    }
    Ok(if own.is_file() && is_passive(&real) {
        Action::Open(real)
    } else {
        Action::Reveal(real)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::{Path, PathBuf};
    use tempfile::{TempDir, tempdir};

    fn folder(files: &[&str]) -> (TempDir, PathBuf) {
        let dir = tempdir().unwrap();
        // The temporary folder may itself be reached through a short name.
        let root = plain(fs::canonicalize(dir.path()).unwrap());
        for file in files {
            fs::write(root.join(file), "").unwrap();
        }
        (dir, root)
    }

    #[test]
    fn documents_and_media_open_with_their_program() {
        let listed = "md markdown mdown mkd txt log csv tsv json xml yaml yml toml pdf png jpg jpeg \
                      gif webp bmp ico mp3 wav ogg mp4 webm mkv docx xlsx pptx odt ods odp zip 7z";
        for ext in listed.split_whitespace() {
            for name in [format!("a.{ext}"), format!("B.{}", ext.to_uppercase())] {
                let (_keep, root) = folder(&[&name]);
                let file = root.join(&name);
                assert_eq!(action_for(&file), Ok(Action::Open(file.clone())), "{name}");
            }
        }
    }

    #[test]
    fn everything_else_is_only_shown_in_its_folder() {
        for name in [
            "a.exe",
            "a.cmd",
            "a.pif",
            "a.url",
            "a.lnk",
            "a.py",
            "a.msc",
            "a.chm",
            "a.html",
            // A browser runs the scripts in one.
            "a.svg",
            "a.docm",
            "a.iso",
            "a.zzzunknown",
            "a",
            ".bat",
            "a.txt.exe",
            "README",
        ] {
            let (_keep, root) = folder(&[name]);
            let file = root.join(name);
            assert_eq!(
                action_for(&file),
                Ok(Action::Reveal(file.clone())),
                "{name}"
            );
        }
    }

    // Opening `LICENSE` through the shell runs a `LICENSE.cmd` beside it.
    #[test]
    fn a_name_without_extension_is_never_opened() {
        let (_keep, root) = folder(&["LICENSE", "LICENSE.cmd"]);
        let file = root.join("LICENSE");
        assert_eq!(action_for(&file), Ok(Action::Reveal(file.clone())));
    }

    #[test]
    fn a_folder_is_shown_even_when_named_like_a_document() {
        let (_keep, root) = folder(&[]);
        let sub = root.join("notes.txt");
        fs::create_dir(&sub).unwrap();
        assert_eq!(action_for(&sub), Ok(Action::Reveal(sub.clone())));
    }

    #[test]
    fn the_real_name_is_what_counts() {
        let (_keep, root) = folder(&["a.txt"]);
        // Windows drops the dot, so this is `a.txt`, and that is what is opened.
        assert_eq!(
            action_for(&root.join("a.txt.")),
            Ok(Action::Open(root.join("a.txt")))
        );
    }

    #[cfg(windows)]
    #[test]
    fn a_link_to_another_file_is_not_followed() {
        let (_keep, root) = folder(&["a.cmd"]);
        let link = root.join("a.txt");
        // Needs developer mode or elevation.
        if std::os::windows::fs::symlink_file(root.join("a.cmd"), &link).is_err() {
            eprintln!("skipped: no permission to make a symbolic link");
            return;
        }
        assert_eq!(action_for(&link), Ok(Action::Reveal(link.clone())));
    }

    #[test]
    fn a_missing_file_is_reported() {
        let (_keep, root) = folder(&[]);
        assert!(action_for(&root.join("gone.txt")).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn only_files_on_a_local_drive() {
        let (_keep, root) = folder(&["a.txt"]);
        let real = root.join("a.txt").to_str().unwrap().to_string();
        for path in [
            r"\\host\share\a.txt".to_string(),
            "//host/share/a.txt".to_string(),
            format!(r"\\?\{real}"),
            format!(r"\\.\{real}"),
            format!("//?/{real}"),
            "a.txt".to_string(),
            r"\a.txt".to_string(),
            "C:a.txt".to_string(),
        ] {
            assert_eq!(
                action_for(Path::new(&path)),
                Err(AppError::NotLocal),
                "{path}"
            );
        }
    }
}
