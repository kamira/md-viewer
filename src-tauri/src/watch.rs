//! Tells when the open document changes on disk.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::time::Duration;

use notify::{Event, RecommendedWatcher, RecursiveMode, Watcher};

/// How long the file must be left alone before a change is reported.
const DEBOUNCE: Duration = Duration::from_millis(250);

/// Watching stops when this is dropped.
pub struct WatchHandle {
    _watcher: RecommendedWatcher,
}

/// Calls `on_change` after the file at `path` is written, replaced or removed.
///
/// The folder is watched, not the file: editors that save by replacing the file
/// would otherwise end the watch.
pub fn watch(path: PathBuf, on_change: impl Fn() + Send + 'static) -> notify::Result<WatchHandle> {
    let (Some(dir), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(notify::Error::generic("not a file path"));
    };
    let name = name.to_os_string();
    let (tx, rx) = channel();
    let mut watcher = notify::recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        // Access events include our own reading of the file.
        if !event.kind.is_access() && event.paths.iter().any(|p| is_named(p, &name)) {
            let _ = tx.send(());
        }
    })?;
    watcher.watch(dir, RecursiveMode::NonRecursive)?;

    // Dropping the watcher drops the sender, which ends this thread.
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            loop {
                match rx.recv_timeout(DEBOUNCE) {
                    Ok(()) => {}
                    Err(RecvTimeoutError::Timeout) => break,
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
            on_change();
        }
    });
    Ok(WatchHandle { _watcher: watcher })
}

fn is_named(path: &Path, name: &OsStr) -> bool {
    path.file_name().is_some_and(|other| {
        // Windows file names ignore case.
        if cfg!(windows) {
            other.to_string_lossy().to_lowercase() == name.to_string_lossy().to_lowercase()
        } else {
            other == name
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc::{Receiver, channel};
    use std::time::Duration;
    use tempfile::tempdir;

    const LIMIT: Duration = Duration::from_secs(3);
    const QUIET: Duration = Duration::from_millis(700);

    fn watched(path: PathBuf) -> (WatchHandle, Receiver<()>) {
        let (tx, rx) = channel();
        let handle = watch(path, move || {
            let _ = tx.send(());
        })
        .unwrap();
        (handle, rx)
    }

    #[test]
    fn watcher_survives_atomic_replace() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("文件 a.md");
        fs::write(&path, "1").unwrap();
        let (_handle, changes) = watched(path.clone());

        let tmp = dir.path().join("文件 a.md.tmp");
        fs::write(&tmp, "2").unwrap();
        fs::rename(&tmp, &path).unwrap();
        changes.recv_timeout(LIMIT).expect("replace not seen");
        assert!(changes.recv_timeout(QUIET).is_err(), "reported twice");

        fs::write(&path, "3").unwrap();
        changes.recv_timeout(LIMIT).expect("later write not seen");
        assert!(changes.recv_timeout(QUIET).is_err(), "reported twice");
    }

    #[test]
    fn watcher_ignores_other_files_and_reading() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "1").unwrap();
        let (_handle, changes) = watched(path.clone());

        fs::write(dir.path().join("b.md"), "x").unwrap();
        fs::read(&path).unwrap();
        assert!(changes.recv_timeout(QUIET).is_err());
    }

    #[test]
    fn dropped_watcher_reports_nothing_more() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("a.md");
        fs::write(&path, "1").unwrap();
        let (handle, changes) = watched(path.clone());
        drop(handle);

        fs::write(&path, "2").unwrap();
        assert!(changes.recv_timeout(QUIET).is_err());
    }
}
