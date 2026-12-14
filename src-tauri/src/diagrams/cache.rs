//! Rendered SVGs, kept in memory and on disk under a hash of their input.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

pub struct Cache {
    dir: Option<PathBuf>,
    mem: Mutex<HashMap<String, String>>,
}

impl Cache {
    pub fn new(dir: Option<PathBuf>) -> Self {
        Cache {
            dir,
            mem: Mutex::default(),
        }
    }

    /// Where the application keeps its drawings; `None` without a user profile.
    pub fn default_dir() -> Option<PathBuf> {
        Some(dirs::cache_dir()?.join("md-viewer").join("diagrams"))
    }

    /// The SHA-256 of the app version and the three fields, as hex.
    pub fn key(kind: &str, opts: &str, source: &str) -> String {
        versioned_key(env!("CARGO_PKG_VERSION"), kind, opts, source)
    }

    pub fn get(&self, k: &str) -> Option<String> {
        if let Some(svg) = self.memory().get(k) {
            return Some(svg.clone());
        }
        let svg = fs::read_to_string(self.file(k)?).ok()?;
        self.memory().insert(k.to_string(), svg.clone());
        Some(svg)
    }

    pub fn put(&self, k: &str, svg: &str) {
        self.memory().insert(k.to_string(), svg.to_string());
        if let Some(path) = self.file(k) {
            // The disk copy only saves a later redraw, so failing is harmless.
            let _ = write_whole(&path, svg);
        }
    }

    fn file(&self, k: &str) -> Option<PathBuf> {
        Some(self.dir.as_ref()?.join(format!("{k}.svg")))
    }

    fn memory(&self) -> MutexGuard<'_, HashMap<String, String>> {
        // A panic cannot leave the map half updated.
        self.mem.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn versioned_key(version: &str, kind: &str, opts: &str, source: &str) -> String {
    let mut hash = Sha256::new();
    for field in [version, kind, opts, source] {
        // The length keeps one field's end apart from the next one's start.
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    hash.finalize().iter().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// Writes a temporary file and renames it, so no reader sees half a file.
fn write_whole(path: &Path, content: &str) -> io::Result<()> {
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir)?;
    let mut file = NamedTempFile::new_in(dir)?;
    file.write_all(content.as_bytes())?;
    file.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    #[test]
    fn cache_key_changes_with_opts() {
        let key = Cache::key("d2", "a", "x -> y");
        assert_eq!(key.len(), 64);
        assert!(key.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(key, Cache::key("d2", "a", "x -> y"));
        assert_ne!(key, Cache::key("d2", "b", "x -> y"));
        assert_ne!(key, Cache::key("tikz", "a", "x -> y"));
        assert_ne!(key, Cache::key("d2", "a", "x -> z"));
    }

    // A new version may draw the same source differently.
    #[test]
    fn cache_key_changes_with_the_app_version() {
        let key = |version| versioned_key(version, "d2", "a", "x");
        assert_ne!(key("0.1.0"), key("0.2.0"));
        assert_eq!(Cache::key("d2", "a", "x"), key(env!("CARGO_PKG_VERSION")));
    }

    #[test]
    fn cache_key_does_not_blur_field_boundaries() {
        assert_ne!(Cache::key("d2", "ab", "c"), Cache::key("d2", "a", "bc"));
    }

    #[test]
    fn cache_survives_restart_through_disk() {
        let dir = tempdir().unwrap();
        let nested = dir.path().join("diagrams");
        Cache::new(Some(nested.clone())).put("k", "<svg/>");
        assert_eq!(
            std::fs::read_to_string(nested.join("k.svg")).unwrap(),
            "<svg/>"
        );
        assert_eq!(
            Cache::new(Some(nested.clone())).get("k").as_deref(),
            Some("<svg/>")
        );
        assert_eq!(Cache::new(Some(nested)).get("other"), None);
    }

    #[test]
    fn default_dir_is_under_the_user_cache() {
        assert_eq!(
            Cache::default_dir(),
            dirs::cache_dir().map(|d| d.join("md-viewer").join("diagrams"))
        );
    }

    #[test]
    fn cache_without_directory_is_memory_only() {
        let cache = Cache::new(None);
        assert_eq!(cache.get("k"), None);
        cache.put("k", "<svg/>");
        assert_eq!(cache.get("k").as_deref(), Some("<svg/>"));
    }
}
