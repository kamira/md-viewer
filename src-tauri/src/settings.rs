//! Settings file and external tool discovery.

use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};

const MAX_RECENT_FILES: usize = 10;

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Light,
    Dark,
}

/// The interface language. `System` follows the system's: Chinese for `zh*`,
/// English otherwise (decided by the page, which knows the system language).
#[derive(Serialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Language {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[serde(rename = "en")]
    En,
}

/// Anything but a known language is `System`, so a hand-edited file keeps
/// the rest of its settings.
impl<'de> Deserialize<'de> for Language {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = serde_json::Value::deserialize(deserializer)?;
        Ok(match value.as_str() {
            Some("zh-TW") => Language::ZhTw,
            Some("en") => Language::En,
            _ => Language::System,
        })
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    pub theme: Theme,
    pub language: Language,
    pub tools: ToolPaths,
    pub plantuml_layout: String,
    pub tikz_cjk_font: String,
    pub diagram_timeout_secs: u64,
    pub toc_width: u32,
    pub toc_visible: bool,
    /// Newest first, at most 10.
    pub recent_files: Vec<String>,
    /// Documents whose TikZ may always run.
    pub tikz_trusted_docs: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            theme: Theme::System,
            language: Language::System,
            tools: ToolPaths::default(),
            plantuml_layout: "smetana".into(),
            tikz_cjk_font: "Microsoft JhengHei".into(),
            diagram_timeout_secs: 15,
            toc_width: 220,
            toc_visible: true,
            recent_files: Vec::new(),
            tikz_trusted_docs: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ToolPaths {
    pub java: Option<PathBuf>,
    pub plantuml_jar: Option<PathBuf>,
    pub d2: Option<PathBuf>,
    pub xelatex: Option<PathBuf>,
    pub latex: Option<PathBuf>,
    pub dvisvgm: Option<PathBuf>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Java,
    PlantUmlJar,
    D2,
    Xelatex,
    Latex,
    Dvisvgm,
}

/// `<config dir>/md-viewer/settings.json`.
pub fn settings_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("md-viewer")
        .join("settings.json")
}

/// Reads the settings file. A missing, unreadable or invalid file gives the
/// defaults; [`save`] keeps a copy of an invalid one.
pub fn load() -> Settings {
    load_from(&settings_path())
}

fn load_from(path: &Path) -> Settings {
    let mut s = std::fs::read(path)
        .ok()
        .and_then(|bytes| parse(&bytes).ok())
        .unwrap_or_default();
    if s.diagram_timeout_secs == 0 {
        s.diagram_timeout_secs = Settings::default().diagram_timeout_secs;
    }
    s
}

/// Parses the file contents, allowing the UTF-8 BOM some editors add.
fn parse(bytes: &[u8]) -> serde_json::Result<Settings> {
    serde_json::from_slice(bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes))
}

/// Writes the settings file. An existing file that cannot be parsed is first
/// copied to `settings.json.bad`; if it cannot be read or copied, nothing is
/// written.
pub fn save(s: &Settings) -> io::Result<()> {
    save_to(s, &settings_path())
}

fn save_to(s: &Settings, path: &Path) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    back_up_if_invalid(path)?;
    let json = serde_json::to_vec_pretty(s).map_err(io::Error::other)?;
    std::fs::write(path, json)
}

fn back_up_if_invalid(path: &Path) -> io::Result<()> {
    match std::fs::read(path) {
        Ok(bytes) if parse(&bytes).is_err() => {
            std::fs::write(path.with_extension("json.bad"), bytes)
        }
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

/// Moves `path` to the front of the recent files list.
pub fn push_recent(s: &mut Settings, path: &str) {
    s.recent_files.retain(|p| p != path);
    s.recent_files.insert(0, path.to_string());
    s.recent_files.truncate(MAX_RECENT_FILES);
}

/// Whether the recent file at `path` still exists; if not, it leaves the list.
pub fn check_recent(s: &mut Settings, path: &str) -> bool {
    let exists = Path::new(path).is_file();
    if !exists {
        s.recent_files.retain(|p| p != path);
    }
    exists
}

/// Whether the user chose to always run the TikZ of the document at `doc`, an
/// absolute path.
pub fn is_tikz_trusted(s: &Settings, doc: &Path) -> bool {
    let doc = comparable(doc);
    s.tikz_trusted_docs
        .iter()
        .any(|trusted| comparable(Path::new(trusted)) == doc)
}

/// Remembers that the TikZ of `doc` may always run. A path that is not Unicode
/// cannot be written to the settings file and is not remembered.
pub fn trust_tikz(s: &mut Settings, doc: &Path) {
    if let Some(path) = doc.to_str()
        && !is_tikz_trusted(s, doc)
    {
        s.tikz_trusted_docs.push(path.to_string());
    }
}

/// Windows file names ignore case. Comparing paths, not text, also treats both
/// slashes alike there.
fn comparable(path: &Path) -> PathBuf {
    match path.to_str() {
        Some(text) if cfg!(windows) => text.to_lowercase().into(),
        _ => path.to_path_buf(),
    }
}

/// Finds an external tool: the configured file, then the environment
/// (`JAVA_HOME`, `PLANTUML_JAR`), then `path_lookup` with the executable name.
/// plantuml.jar is not an executable, so it is never looked up.
pub fn locate(
    tool: Tool,
    s: &Settings,
    env: &dyn Fn(&str) -> Option<String>,
    path_lookup: &dyn Fn(&str) -> Option<PathBuf>,
) -> Option<PathBuf> {
    let tools = &s.tools;
    let (configured, name) = match tool {
        Tool::Java => (&tools.java, Some("java")),
        Tool::PlantUmlJar => (&tools.plantuml_jar, None),
        Tool::D2 => (&tools.d2, Some("d2")),
        Tool::Xelatex => (&tools.xelatex, Some("xelatex")),
        Tool::Latex => (&tools.latex, Some("latex")),
        Tool::Dvisvgm => (&tools.dvisvgm, Some("dvisvgm")),
    };
    let executable = name.map(|n| format!("{n}{}", std::env::consts::EXE_SUFFIX));

    if let Some(path) = configured.as_ref().filter(|p| p.is_file()) {
        return Some(path.clone());
    }

    // An empty variable counts as unset, so it cannot become a relative path.
    let var = |key: &str| env(key).filter(|v| !v.is_empty()).map(PathBuf::from);
    let from_env = match tool {
        Tool::Java => var("JAVA_HOME")
            .zip(executable.as_ref())
            .map(|(home, exe)| home.join("bin").join(exe)),
        Tool::PlantUmlJar => var("PLANTUML_JAR"),
        _ => None,
    };
    if let Some(path) = from_env.filter(|p| p.is_file()) {
        return Some(path);
    }

    path_lookup(&executable?)
}

/// The production `path_lookup` for [`locate`]: searches `PATH`.
pub fn which_on_path(name: &str) -> Option<PathBuf> {
    which::which(name).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::fs;
    use tempfile::tempdir;

    fn assert_defaults(s: &Settings) {
        assert_eq!(s.theme, Theme::System);
        assert_eq!(s.tools, ToolPaths::default());
        assert_eq!(s.plantuml_layout, "smetana");
        assert_eq!(s.tikz_cjk_font, "Microsoft JhengHei");
        assert_eq!(s.diagram_timeout_secs, 15);
        assert_eq!(s.toc_width, 220);
        assert!(s.toc_visible);
        assert!(s.recent_files.is_empty());
        assert!(s.tikz_trusted_docs.is_empty());
        assert_eq!(s.language, Language::System);
    }

    fn touch(path: &Path) -> PathBuf {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, b"").unwrap();
        path.to_path_buf()
    }

    fn exe(name: &str) -> String {
        format!("{name}{}", std::env::consts::EXE_SUFFIX)
    }

    #[test]
    fn defaults_when_missing_or_corrupt() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_defaults(&load_from(&path));

        for bad in ["{not json", "", r#"{"diagram_timeout_secs":"soon"}"#] {
            fs::write(&path, bad).unwrap();
            assert_defaults(&load_from(&path));
        }
    }

    #[test]
    fn unknown_language_falls_back_to_system() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        for bad in [r#""fr""#, "3", "null", r#""ZH-TW""#, "{}"] {
            fs::write(&path, format!(r#"{{"language":{bad},"toc_width":300}}"#)).unwrap();
            let s = load_from(&path);
            assert_eq!(s.language, Language::System, "{bad}");
            assert_eq!(s.toc_width, 300, "{bad}");
        }
        fs::write(&path, "{}").unwrap();
        assert_eq!(load_from(&path).language, Language::System);
    }

    #[test]
    fn language_round_trips() {
        for (language, json) in [
            (Language::System, r#""system""#),
            (Language::ZhTw, r#""zh-TW""#),
            (Language::En, r#""en""#),
        ] {
            assert_eq!(serde_json::to_string(&language).unwrap(), json);
            assert_eq!(serde_json::from_str::<Language>(json).unwrap(), language);
        }
    }

    #[test]
    fn a_missing_recent_file_is_removed() {
        let dir = tempdir().unwrap();
        let here = touch(&dir.path().join("here.md"));
        let here = here.to_string_lossy().into_owned();
        let gone = dir.path().join("gone.md").to_string_lossy().into_owned();
        let mut s = Settings {
            recent_files: vec![gone.clone(), here.clone()],
            ..Settings::default()
        };
        assert!(check_recent(&mut s, &here));
        assert!(!check_recent(&mut s, &gone));
        assert_eq!(s.recent_files, [here]);
    }

    #[test]
    fn partial_json_fills_defaults() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"theme":"dark"}"#).unwrap();
        let mut s = load_from(&path);
        assert_eq!(s.theme, Theme::Dark);
        s.theme = Theme::System;
        assert_defaults(&s);

        fs::write(&path, r#"{"tools":{"d2":"x/d2"}}"#).unwrap();
        let tools = load_from(&path).tools;
        assert_eq!(tools.d2, Some(PathBuf::from("x/d2")));
        assert_eq!(tools.java, None);
    }

    #[test]
    fn save_creates_directory_and_round_trips() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("md-viewer").join("settings.json");
        let mut s = Settings {
            theme: Theme::Light,
            diagram_timeout_secs: 30,
            toc_visible: false,
            recent_files: vec!["D:\\我的 文件\\a.md".into()],
            ..Settings::default()
        };
        s.tools.plantuml_jar = Some(PathBuf::from("plantuml.jar"));

        save_to(&s, &path).unwrap();

        assert_eq!(load_from(&path), s);
        let json = fs::read_to_string(&path).unwrap();
        assert!(json.contains(r#""theme": "light""#), "{json}");
    }

    #[test]
    fn file_with_utf8_bom_loads_and_is_not_backed_up() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, b"\xEF\xBB\xBF{\"theme\":\"dark\"}").unwrap();

        let s = load_from(&path);
        assert_eq!(s.theme, Theme::Dark);

        save_to(&s, &path).unwrap();
        assert!(!dir.path().join("settings.json.bad").exists());
    }

    #[test]
    fn save_over_good_or_missing_file_makes_no_backup() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        save_to(&Settings::default(), &path).unwrap();
        save_to(&Settings::default(), &path).unwrap();
        assert!(!dir.path().join("settings.json.bad").exists());
    }

    #[test]
    fn save_keeps_a_copy_of_a_corrupt_file() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let original: &[u8] = b"{\"tools\":{\"d2\":\"C:\\tools\\d2.exe\"},}\r\n\xff";
        fs::write(&path, original).unwrap();

        save_to(&load_from(&path), &path).unwrap();

        assert_eq!(
            fs::read(dir.path().join("settings.json.bad")).unwrap(),
            original
        );
        assert_defaults(&load_from(&path));
        assert_ne!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn save_does_not_write_when_the_backup_fails() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, b"{typo").unwrap();
        // A directory in the way makes the copy fail.
        fs::create_dir(dir.path().join("settings.json.bad")).unwrap();

        assert!(save_to(&Settings::default(), &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"{typo");
    }

    #[cfg(windows)]
    #[test]
    fn save_does_not_write_when_the_file_cannot_be_read() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_WRITE: u32 = 2;

        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, b"{typo").unwrap();
        // Others may write the file but not read it while this handle is open.
        let lock = fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_WRITE)
            .open(&path)
            .unwrap();

        assert!(save_to(&Settings::default(), &path).is_err());
        drop(lock);
        assert_eq!(fs::read(&path).unwrap(), b"{typo");
    }

    #[test]
    fn zero_timeout_loads_as_default() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, r#"{"diagram_timeout_secs":0,"theme":"dark"}"#).unwrap();
        let s = load_from(&path);
        assert_eq!(s.diagram_timeout_secs, 15);
        assert_eq!(s.theme, Theme::Dark);

        fs::write(&path, r#"{"diagram_timeout_secs":1}"#).unwrap();
        assert_eq!(load_from(&path).diagram_timeout_secs, 1);
    }

    #[test]
    fn settings_path_is_under_md_viewer() {
        assert!(settings_path().ends_with("md-viewer/settings.json"));
    }

    #[test]
    fn locate_prefers_setting_then_env_then_path() {
        let dir = tempdir().unwrap();
        let configured = touch(&dir.path().join("configured").join(exe("java")));
        let java_home = dir.path().join("jdk");
        let from_env = touch(&java_home.join("bin").join(exe("java")));
        let from_path = dir.path().join("on-path").join(exe("java"));

        let env =
            |key: &str| (key == "JAVA_HOME").then(|| java_home.to_string_lossy().into_owned());
        let no_env = |_: &str| None;
        let lookup = |name: &str| (name == exe("java")).then(|| from_path.clone());
        let no_lookup = |_: &str| None;

        let mut s = Settings::default();
        s.tools.java = Some(configured.clone());
        assert_eq!(locate(Tool::Java, &s, &env, &lookup), Some(configured));

        // A setting that points at a missing file or a directory is skipped.
        for stale in [dir.path().join("gone"), dir.path().to_path_buf()] {
            s.tools.java = Some(stale);
            assert_eq!(
                locate(Tool::Java, &s, &env, &lookup),
                Some(from_env.clone())
            );
        }

        assert_eq!(
            locate(Tool::Java, &s, &no_env, &lookup),
            Some(from_path.clone())
        );
        assert_eq!(locate(Tool::Java, &s, &no_env, &no_lookup), None);

        // JAVA_HOME without a java executable falls through to the path lookup.
        let broken = |_: &str| Some(dir.path().join("no-jdk").to_string_lossy().into_owned());
        assert_eq!(
            locate(Tool::Java, &s, &broken, &lookup),
            Some(from_path.clone())
        );
    }

    #[test]
    fn locate_plantuml_jar_uses_setting_then_env_and_never_path() {
        let dir = tempdir().unwrap();
        let configured = touch(&dir.path().join("a").join("plantuml.jar"));
        let from_env = touch(&dir.path().join("b").join("plantuml.jar"));
        let env =
            |key: &str| (key == "PLANTUML_JAR").then(|| from_env.to_string_lossy().into_owned());
        let no_env = |_: &str| None;
        let lookup = |_: &str| -> Option<PathBuf> { panic!("the jar is not searched on PATH") };

        let mut s = Settings::default();
        s.tools.plantuml_jar = Some(configured.clone());
        assert_eq!(
            locate(Tool::PlantUmlJar, &s, &env, &lookup),
            Some(configured)
        );

        s.tools.plantuml_jar = Some(dir.path().join("gone.jar"));
        assert_eq!(
            locate(Tool::PlantUmlJar, &s, &env, &lookup),
            Some(from_env.clone())
        );
        assert_eq!(locate(Tool::PlantUmlJar, &s, &no_env, &lookup), None);
    }

    #[test]
    fn locate_ignores_empty_environment_variables() {
        // An empty JAVA_HOME would otherwise resolve `bin/java` against the current directory.
        let asked = RefCell::new(Vec::new());
        let env = |key: &str| {
            asked.borrow_mut().push(key.to_string());
            Some(String::new())
        };
        let lookup = |name: &str| Some(PathBuf::from(name));
        let s = Settings::default();

        assert_eq!(
            locate(Tool::Java, &s, &env, &lookup),
            Some(PathBuf::from(exe("java")))
        );
        assert_eq!(locate(Tool::PlantUmlJar, &s, &env, &lookup), None);
        assert_eq!(*asked.borrow(), ["JAVA_HOME", "PLANTUML_JAR"]);
    }

    #[test]
    fn locate_maps_each_tool_to_its_setting_and_executable() {
        let dir = tempdir().unwrap();
        let no_env = |_: &str| None;
        let lookup = |name: &str| Some(PathBuf::from(name));
        let cases = [
            (Tool::D2, "d2"),
            (Tool::Xelatex, "xelatex"),
            (Tool::Latex, "latex"),
            (Tool::Dvisvgm, "dvisvgm"),
        ];

        for (tool, name) in cases {
            let mut s = Settings::default();
            assert_eq!(
                locate(tool, &s, &no_env, &lookup),
                Some(PathBuf::from(exe(name)))
            );

            let configured = touch(&dir.path().join(name));
            let slot = match tool {
                Tool::D2 => &mut s.tools.d2,
                Tool::Xelatex => &mut s.tools.xelatex,
                Tool::Latex => &mut s.tools.latex,
                Tool::Dvisvgm => &mut s.tools.dvisvgm,
                Tool::Java | Tool::PlantUmlJar => unreachable!(),
            };
            *slot = Some(configured.clone());
            assert_eq!(locate(tool, &s, &no_env, &lookup), Some(configured));
        }
    }

    #[test]
    fn tikz_trust_is_per_document() {
        let mut s = Settings::default();
        let doc = Path::new(r"D:\我的 文件\a.md");
        assert!(!is_tikz_trusted(&s, doc));

        trust_tikz(&mut s, doc);
        trust_tikz(&mut s, doc);
        assert!(is_tikz_trusted(&s, doc));
        assert_eq!(s.tikz_trusted_docs, [r"D:\我的 文件\a.md"]);
        for other in [
            r"D:\我的 文件\b.md",
            r"D:\我的 文件",
            r"D:\我的 文件\a.md.bak",
        ] {
            assert!(!is_tikz_trusted(&s, Path::new(other)), "{other}");
        }
    }

    /// Windows file names ignore case, and either slash separates them.
    #[cfg(windows)]
    #[test]
    fn tikz_trust_ignores_case_and_slash_direction() {
        let mut s = Settings::default();
        trust_tikz(&mut s, Path::new(r"D:\Docs\Ärger.md"));
        let same = Path::new("d:/docs/äRGER.MD");
        assert!(is_tikz_trusted(&s, same));
        trust_tikz(&mut s, same);
        assert_eq!(s.tikz_trusted_docs.len(), 1);
    }

    #[test]
    fn push_recent_dedupes_and_caps_at_10() {
        let mut s = Settings {
            recent_files: Vec::new(),
            ..Settings::default()
        };
        for i in 0..12 {
            push_recent(&mut s, &format!("{i}.md"));
        }
        assert_eq!(s.recent_files.len(), 10);
        assert_eq!(s.recent_files.first().unwrap(), "11.md");
        assert_eq!(s.recent_files.last().unwrap(), "2.md");

        push_recent(&mut s, "5.md");
        assert_eq!(s.recent_files.len(), 10);
        assert_eq!(s.recent_files[..2], ["5.md", "11.md"]);
        assert_eq!(s.recent_files.iter().filter(|p| *p == "5.md").count(), 1);
    }
}
