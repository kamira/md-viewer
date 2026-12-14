//! Tauri commands, the events they send, and the state behind them.

use std::collections::{HashMap, HashSet};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use percent_encoding::percent_decode_str;
use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::diagrams::cache::Cache;
use crate::diagrams::{DiagramEnv, DiagramError, render_job};
use crate::document::{read_markdown, word_count};
use crate::files::{self, Action};
use crate::images;
use crate::pdf;
use crate::render::{DiagramJob, DiagramKind, RenderCtx, TocEntry, render};
use crate::settings::{self, Settings, Theme};
use crate::watch::{self, WatchHandle};

/// How many diagrams are drawn at a time, across all windows.
const WORKERS: usize = 4;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing guarded here can be left half updated by a panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Load = dyn Fn() -> Settings + Send + Sync;
type Save = dyn Fn(&Settings) -> io::Result<()> + Send + Sync;

/// The one way to the settings file, so that two windows cannot interleave
/// their load-change-save.
pub struct SettingsStore {
    load: Box<Load>,
    save: Box<Save>,
    lock: Mutex<()>,
}

impl SettingsStore {
    pub fn new(
        load: impl Fn() -> Settings + Send + Sync + 'static,
        save: impl Fn(&Settings) -> io::Result<()> + Send + Sync + 'static,
    ) -> Self {
        SettingsStore {
            load: Box::new(load),
            save: Box::new(save),
            lock: Mutex::new(()),
        }
    }

    pub fn read(&self) -> Settings {
        // Saving is not atomic, so reading waits for it too.
        let _guard = lock(&self.lock);
        (self.load)()
    }

    pub fn modify(&self, change: impl FnOnce(&mut Settings)) -> io::Result<()> {
        let _guard = lock(&self.lock);
        let mut s = (self.load)();
        change(&mut s);
        (self.save)(&s)
    }

    /// Writes the current settings to `path`, the file `save` writes, if there
    /// is none yet.
    pub fn create_if_missing(&self, path: &Path) -> io::Result<()> {
        let _guard = lock(&self.lock);
        if path.try_exists()? {
            return Ok(());
        }
        (self.save)(&(self.load)())
    }
}

/// What a window shows.
pub struct OpenDoc {
    pub version: u64,
    pub path: PathBuf,
    pub jobs: Vec<DiagramJob>,
    pub images: Vec<PathBuf>,
    pub watcher: Option<WatchHandle>,
}

#[derive(Serialize, Clone, Debug)]
pub struct DiagramReady {
    pub version: u64,
    pub id: String,
    pub svg: Option<String>,
    pub error: Option<DiagramError>,
}

#[derive(Default)]
struct WindowState {
    initial_path: Option<String>,
    /// The version handed to the newest open.
    issued: u64,
    doc: Option<OpenDoc>,
    /// Documents whose TikZ the user let run once.
    tikz_once: HashSet<PathBuf>,
    /// The files that links of the shown document were resolved to: all that
    /// `open_file` may touch.
    linked: HashSet<PathBuf>,
    /// The PDF files written for this window, which `open_file` may open too.
    exported: HashSet<PathBuf>,
}

type Windows = Arc<Mutex<HashMap<String, WindowState>>>;

fn shown_version(windows: &Windows, label: &str) -> Option<u64> {
    lock(windows).get(label)?.doc.as_ref().map(|d| d.version)
}

fn tikz_sources(jobs: &[DiagramJob]) -> impl Iterator<Item = &str> {
    jobs.iter()
        .filter(|job| matches!(job.kind, DiagramKind::Tikz))
        .map(|job| job.source.as_str())
}

type Task = Box<dyn FnOnce() + Send>;

/// A fixed number of threads that run tasks in the order they were queued.
struct Pool(Sender<Task>);

impl Pool {
    fn new(threads: usize) -> Self {
        let (tx, rx) = channel::<Task>();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..threads {
            let rx = rx.clone();
            std::thread::spawn(move || {
                loop {
                    // The lock is released before the task runs.
                    let task = lock(&rx).recv();
                    let Ok(task) = task else { break };
                    task();
                }
            });
        }
        Pool(tx)
    }

    fn run(&self, task: impl FnOnce() + Send + 'static) {
        // Sending fails only if every worker is gone.
        let _ = self.0.send(Box::new(task));
    }
}

pub struct AppState {
    pub settings: SettingsStore,
    windows: Windows,
    pool: Pool,
}

impl AppState {
    pub fn new(settings: SettingsStore) -> Self {
        AppState {
            settings,
            windows: Windows::default(),
            pool: Pool::new(WORKERS),
        }
    }

    pub fn set_initial_path(&self, label: &str, path: String) {
        let mut windows = lock(&self.windows);
        windows.entry(label.into()).or_default().initial_path = Some(path);
    }

    pub fn initial_path(&self, label: &str) -> Option<String> {
        lock(&self.windows).get(label)?.initial_path.clone()
    }

    /// The version number for a document about to be opened in the window.
    pub fn begin(&self, label: &str) -> u64 {
        let mut windows = lock(&self.windows);
        let window = windows.entry(label.into()).or_default();
        window.issued += 1;
        window.issued
    }

    /// Makes `doc` what the window shows, unless an open begun later got there
    /// first.
    pub fn commit(&self, label: &str, doc: OpenDoc) -> bool {
        let mut windows = lock(&self.windows);
        // No entry means the window was closed meanwhile.
        let Some(window) = windows.get_mut(label) else {
            return false;
        };
        if window.doc.as_ref().is_some_and(|d| d.version > doc.version) {
            return false;
        }
        if let Some(shown) = &window.doc {
            if shown.path != doc.path {
                window.linked.clear();
                window.tikz_once.clear();
            } else if !tikz_sources(&shown.jobs).eq(tikz_sources(&doc.jobs)) {
                window.tikz_once.clear();
            }
        }
        window.doc = Some(doc);
        true
    }

    /// Where a link leads. A file link of the shown document is remembered.
    pub fn resolve_link(&self, label: &str, from: &str, href: &str) -> LinkTarget {
        let target = link_target(from, href);
        if let LinkTarget::Other { path } = &target
            && let Some(window) = lock(&self.windows).get_mut(label)
            && window
                .doc
                .as_ref()
                .is_some_and(|d| d.path == Path::new(from))
        {
            window.linked.insert(path.into());
        }
        target
    }

    /// Whether a link of the document the window shows led to `path`, or the
    /// window exported it.
    pub fn linked(&self, label: &str, path: &Path) -> bool {
        lock(&self.windows)
            .get(label)
            .is_some_and(|w| w.linked.contains(path) || w.exported.contains(path))
    }

    pub fn note_exported(&self, label: &str, path: &Path) {
        if let Some(window) = lock(&self.windows).get_mut(label) {
            window.exported.insert(path.into());
        }
    }

    fn shown_path(&self, label: &str) -> Option<PathBuf> {
        Some(lock(&self.windows).get(label)?.doc.as_ref()?.path.clone())
    }

    /// Exports the window's document: `ask` gets the folder and the file name to
    /// offer, and `write` only the file that was chosen there.
    pub async fn export<A, W>(
        &self,
        label: &str,
        ask: impl FnOnce(PathBuf, String) -> A,
        write: impl FnOnce(PathBuf) -> W,
    ) -> Result<Option<String>, String>
    where
        A: Future<Output = Option<PathBuf>>,
        W: Future<Output = Result<(), String>>,
    {
        let doc = self.shown_path(label).ok_or("尚未開啟文件")?;
        let dir = doc.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut name = doc.file_stem().unwrap_or_default().to_os_string();
        name.push(".pdf");
        let Some(path) = ask(dir, name.to_string_lossy().into_owned()).await else {
            return Ok(None);
        };
        // The dialog can stay open for long.
        if self.shown_path(label) != Some(doc) {
            return Err("畫面上的文件已變更，未匯出 PDF".into());
        }
        check_pdf_path(&path)?;
        write(path.clone()).await?;
        self.note_exported(label, &path);
        Ok(Some(path.to_string_lossy().into_owned()))
    }

    /// The watched file at `path` was written, replaced or removed.
    pub fn file_changed(&self, label: &str, path: &Path) {
        // "Run once" was for the text the user was looking at.
        if let Some(window) = lock(&self.windows).get_mut(label) {
            window.tikz_once.remove(path);
        }
    }

    pub fn image(&self, label: &str, uri_path: &str) -> Option<PathBuf> {
        let windows = lock(&self.windows);
        let doc = windows.get(label)?.doc.as_ref()?;
        images::lookup(&doc.images, uri_path).cloned()
    }

    pub fn remove(&self, label: &str) {
        lock(&self.windows).remove(label);
    }

    /// Whether TeX may run for `doc` in this window.
    pub fn tikz_allowed(&self, label: &str, settings: &Settings, doc: &Path) -> bool {
        settings::is_tikz_trusted(settings, doc)
            || lock(&self.windows)
                .get(label)
                .is_some_and(|w| w.tikz_once.contains(doc))
    }

    /// Records the user's consent for the window's document and returns what to
    /// draw again: its TikZ jobs. `path` and `version` say which document the
    /// user was looking at; the consent is for no other.
    pub fn allow_tikz(
        &self,
        label: &str,
        path: &Path,
        version: u64,
        always: bool,
    ) -> Result<Vec<DiagramJob>, String> {
        // One lock, so consent goes to the document whose jobs are returned.
        let jobs = {
            let mut windows = lock(&self.windows);
            let window = windows.get_mut(label).ok_or("尚未開啟文件")?;
            let doc = window.doc.as_ref().ok_or("尚未開啟文件")?;
            if doc.version != version || doc.path != path {
                return Err("畫面上的文件已變更，未執行 TikZ".into());
            }
            let jobs: Vec<DiagramJob> = doc
                .jobs
                .iter()
                .filter(|job| matches!(job.kind, DiagramKind::Tikz))
                .cloned()
                .collect();
            if !always {
                window.tikz_once.insert(path.to_path_buf());
            }
            jobs
        };
        if always {
            self.settings
                .modify(|s| settings::trust_tikz(s, path))
                .map_err(|e| format!("無法儲存設定：{e}"))?;
        }
        Ok(jobs)
    }

    /// Draws `jobs` in the background and hands each result to `emit`, skipping
    /// those the window no longer shows.
    pub fn dispatch(
        &self,
        label: &str,
        version: u64,
        jobs: Vec<DiagramJob>,
        env: DiagramEnv,
        emit: impl Fn(DiagramReady) + Send + Sync + 'static,
    ) {
        let env = Arc::new(env);
        let emit = Arc::new(emit);
        for job in jobs {
            let (env, emit) = (env.clone(), emit.clone());
            let (windows, label) = (self.windows.clone(), label.to_string());
            let current = move || shown_version(&windows, &label) == Some(version);
            self.pool.run(move || {
                if !current() {
                    return;
                }
                let ready = draw(version, &job, &env);
                if current() {
                    emit(ready);
                }
            });
        }
    }

    fn diagram_env(&self, label: &str, doc: &Path) -> DiagramEnv {
        let settings = self.settings.read();
        DiagramEnv {
            tikz_allowed: self.tikz_allowed(label, &settings, doc),
            doc_dir: doc.parent().map(Path::to_path_buf).unwrap_or_default(),
            cache: Cache::new(Cache::default_dir()),
            settings,
        }
    }
}

fn draw(version: u64, job: &DiagramJob, env: &DiagramEnv) -> DiagramReady {
    // A panic must not take a worker with it, or leave the frontend waiting.
    let result = catch_unwind(AssertUnwindSafe(|| render_job(job, env))).unwrap_or_else(|_| {
        Err(DiagramError::Failed {
            message: "繪圖程式發生錯誤".into(),
        })
    });
    let (svg, error) = match result {
        Ok(svg) => (Some(svg), None),
        Err(error) => (None, Some(error)),
    };
    DiagramReady {
        version,
        id: job.id.clone(),
        svg,
        error,
    }
}

/// Draws for one window and sends it, and only it, the results.
fn send_diagrams(app: &AppHandle, label: &str, version: u64, doc: &Path, jobs: Vec<DiagramJob>) {
    let state = app.state::<AppState>();
    let env = state.diagram_env(label, doc);
    let (app, target) = (app.clone(), label.to_string());
    state.dispatch(label, version, jobs, env, move |ready| {
        // Fails only if the window is gone.
        let _ = app.emit_to(EventTarget::webview_window(&target), "diagram-ready", ready);
    });
}

#[derive(Serialize, Clone)]
struct DocumentChanged {
    path: String,
}

#[tauri::command]
pub async fn open_document(
    window: WebviewWindow,
    state: State<'_, AppState>,
    path: String,
) -> Result<DocumentPayload, String> {
    // Not `canonicalize`: its `\\?\` paths confuse the external tools.
    let path = std::path::absolute(&path).map_err(|e| format!("無法讀取此檔案：{e}"))?;
    let shown = path.to_string_lossy().into_owned();
    let label = window.label().to_string();
    let version = state.begin(&label);

    // Watching starts before reading, so no save falls in between.
    let watcher = {
        let (window, path) = (window.clone(), shown.clone());
        watch::watch(PathBuf::from(&shown), move || {
            window
                .state::<AppState>()
                .file_changed(window.label(), Path::new(&path));
            let _ = window.emit_to(
                EventTarget::webview_window(window.label()),
                "document-changed",
                DocumentChanged { path: path.clone() },
            );
        })
        // Without a watcher the document can still be read.
        .ok()
    };

    let file = path.clone();
    let (rendered, words) = tauri::async_runtime::spawn_blocking(move || {
        let text = read_markdown(&file)?;
        let ctx = RenderCtx {
            doc_dir: file.parent().map(Path::to_path_buf).unwrap_or_default(),
            image_url_base: images::url_base(version),
        };
        Ok::<_, String>((render(&text, &ctx), word_count(&text)))
    })
    .await
    .map_err(|e| format!("無法顯示此檔案：{e}"))??;

    let title = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| shown.clone());
    let payload = DocumentPayload {
        path: shown.clone(),
        title: title.clone(),
        html: rendered.html,
        toc: rendered.toc,
        version,
        frontend_diagrams: rendered.frontend_diagrams,
        backend_diagrams: rendered.jobs.len(),
        word_count: words,
    };

    // A superseded open changes nothing; the frontend drops its older version.
    let current = state.commit(
        &label,
        OpenDoc {
            version,
            path: path.clone(),
            jobs: rendered.jobs.clone(),
            images: rendered.images,
            watcher,
        },
    );
    if current {
        send_diagrams(window.app_handle(), &label, version, &path, rendered.jobs);
        // Neither failure keeps the document from being shown.
        if let Err(e) = state.settings.modify(|s| settings::push_recent(s, &shown)) {
            eprintln!("cannot save the recent files: {e}");
        }
        let _ = window.set_title(&format!("{title} — md-viewer"));
    }
    Ok(payload)
}

/// Lets the TikZ of the window's document run, once or from now on, and draws it.
#[tauri::command]
pub fn allow_tikz(
    window: WebviewWindow,
    state: State<'_, AppState>,
    path: String,
    version: u64,
    always: bool,
) -> Result<(), String> {
    let label = window.label();
    let path = PathBuf::from(path);
    let jobs = state.allow_tikz(label, &path, version, always)?;
    send_diagrams(window.app_handle(), label, version, &path, jobs);
    Ok(())
}

#[tauri::command]
pub fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.read()
}

#[tauri::command]
pub fn update_ui_settings(
    state: State<'_, AppState>,
    theme: Option<Theme>,
    toc_width: Option<u32>,
    toc_visible: Option<bool>,
) -> Result<(), String> {
    state
        .settings
        .modify(|s| {
            s.theme = theme.unwrap_or(s.theme);
            s.toc_width = toc_width.unwrap_or(s.toc_width);
            s.toc_visible = toc_visible.unwrap_or(s.toc_visible);
        })
        .map_err(|e| format!("無法儲存設定：{e}"))
}

/// Opens the settings file in the user's editor, writing it first if needed.
#[tauri::command]
pub fn open_settings_file(state: State<'_, AppState>) -> Result<(), String> {
    let path = settings::settings_path();
    state
        .settings
        .create_if_missing(&path)
        .map_err(|e| format!("無法儲存設定：{e}"))?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| format!("無法開啟設定檔：{e}"))
}

/// The document this window was opened for.
#[tauri::command]
pub fn initial_path(window: WebviewWindow, state: State<'_, AppState>) -> Option<String> {
    state.initial_path(window.label())
}

#[derive(Serialize, Debug, PartialEq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LinkTarget {
    Markdown {
        path: String,
        fragment: Option<String>,
    },
    Other {
        path: String,
    },
    Missing {
        path: String,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentPayload {
    pub path: String,
    pub title: String,
    pub html: String,
    pub toc: Vec<TocEntry>,
    pub version: u64,
    pub frontend_diagrams: usize,
    pub backend_diagrams: usize,
    pub word_count: usize,
}

/// Where the link `href` in the document `from` leads.
#[tauri::command]
pub fn resolve_link(
    window: WebviewWindow,
    state: State<'_, AppState>,
    from: String,
    href: String,
) -> LinkTarget {
    state.resolve_link(window.label(), &from, &href)
}

/// Opens a file the document links to with its program, or only shows it in its
/// folder. Here rather than through the opener's permission, which would let the
/// page open any path at all.
#[tauri::command]
pub fn open_file(
    window: WebviewWindow,
    state: State<'_, AppState>,
    path: String,
) -> Result<&'static str, String> {
    let path = PathBuf::from(path);
    if !state.linked(window.label(), &path) {
        return Err("文件中沒有這個連結".into());
    }
    match files::action_for(&path)? {
        Action::Open(file) => tauri_plugin_opener::open_path(file, None::<&str>)
            .map(|()| "opened")
            .map_err(|e| format!("無法開啟檔案：{e}")),
        Action::Reveal(file) => tauri_plugin_opener::reveal_item_in_dir(file)
            .map(|()| "revealed")
            .map_err(|e| format!("無法在資料夾中顯示：{e}")),
    }
}

/// The dialog lets any name be typed; only a PDF gets written.
fn check_pdf_path(path: &Path) -> Result<(), String> {
    let pdf = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if pdf && path.is_absolute() {
        Ok(())
    } else {
        Err("只能匯出為 .pdf 檔".into())
    }
}

/// The user's choice of a file to export to, offered as `name` in `dir`.
async fn ask_pdf_path(window: &WebviewWindow, dir: PathBuf, name: String) -> Option<PathBuf> {
    let (chosen, choice) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .add_filter("PDF", &["pdf"])
        .set_directory(dir)
        .set_file_name(name)
        .save_file(move |path| {
            let _ = chosen.send(path);
        });
    choice.await.ok().flatten()?.into_path().ok()
}

/// Writes the window's page to a PDF file that the user chooses, and returns
/// its path, or nothing if the user chose none. The page names no path, so it
/// cannot have a file written anywhere else.
#[tauri::command]
pub async fn export_pdf(
    window: WebviewWindow,
    state: State<'_, AppState>,
) -> Result<Option<String>, String> {
    // Before asking for a file that could not be written.
    if cfg!(not(windows)) {
        return Err("unsupported".into());
    }
    let window = &window;
    state
        .export(
            window.label(),
            |dir, name| ask_pdf_path(window, dir, name),
            |path| async move { pdf::export(window, &path).await },
        )
        .await
}

fn link_target(from: &str, href: &str) -> LinkTarget {
    let decoded = percent_decode_str(href).decode_utf8_lossy();
    let (file, fragment) = match decoded.split_once('#') {
        Some((file, fragment)) => (file, Some(fragment.to_string())),
        None => (&*decoded, None),
    };

    // `//host/share` names a network path; merely checking whether it exists
    // makes Windows contact the host, so the link's own text may not start one.
    let mut start = file.chars().take(2);
    if start.by_ref().filter(|c| matches!(c, '/' | '\\')).count() == 2 {
        return LinkTarget::Missing {
            path: file.to_string(),
        };
    }

    let from = Path::new(from);
    let joined = match (file.is_empty(), from.parent()) {
        (true, _) => from.to_path_buf(),
        (false, Some(dir)) => dir.join(file),
        (false, None) => PathBuf::from(file),
    };
    let target = std::path::absolute(&joined).unwrap_or(joined);
    let path = target.to_string_lossy().into_owned();
    let markdown = target
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("md") || e.eq_ignore_ascii_case("markdown"));
    if !target.exists() {
        LinkTarget::Missing { path }
    } else if markdown && target.is_file() {
        LinkTarget::Markdown { path, fragment }
    } else {
        LinkTarget::Other { path }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::mpsc::{Receiver, channel};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;
    use tempfile::{TempDir, tempdir};

    /// A store that keeps the settings in memory.
    fn memory_store() -> (SettingsStore, Arc<Mutex<Settings>>) {
        let kept = Arc::new(Mutex::new(Settings::default()));
        let (read, write) = (kept.clone(), kept.clone());
        let store = SettingsStore::new(
            move || {
                let s = read.lock().unwrap().clone();
                // Widens the gap another load-change-save could slip into.
                std::thread::sleep(Duration::from_millis(2));
                s
            },
            move |s| {
                *write.lock().unwrap() = s.clone();
                Ok(())
            },
        );
        (store, kept)
    }

    fn state() -> AppState {
        AppState::new(memory_store().0)
    }

    fn job(id: &str, kind: DiagramKind, source: &str) -> DiagramJob {
        DiagramJob {
            id: id.into(),
            kind,
            source: source.into(),
        }
    }

    fn doc(version: u64, path: &str, jobs: Vec<DiagramJob>, image: &str) -> OpenDoc {
        OpenDoc {
            version,
            path: path.into(),
            jobs,
            images: vec![image.into()],
            watcher: None,
        }
    }

    fn open(state: &AppState, label: &str, path: &str, jobs: Vec<DiagramJob>) -> u64 {
        let version = state.begin(label);
        assert!(state.commit(label, doc(version, path, jobs, "a.png")));
        version
    }

    #[test]
    fn concurrent_settings_changes_are_all_kept() {
        let (store, kept) = memory_store();
        std::thread::scope(|scope| {
            for i in 0..8 {
                let store = &store;
                scope.spawn(move || {
                    store
                        .modify(|s| settings::push_recent(s, &format!("{i}.md")))
                        .unwrap()
                });
            }
        });
        assert_eq!(kept.lock().unwrap().recent_files.len(), 8);
    }

    #[test]
    fn settings_file_is_created_only_when_missing() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let target = path.clone();
        let store = SettingsStore::new(Settings::default, move |_| fs::write(&target, "new"));
        store.create_if_missing(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "new");
        fs::write(&path, "mine").unwrap();
        store.create_if_missing(&path).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
    }

    #[test]
    fn versions_count_up_per_window() {
        let state = state();
        assert_eq!(state.begin("main"), 1);
        assert_eq!(state.begin("main"), 2);
        assert_eq!(state.begin("doc-1"), 1);
    }

    #[test]
    fn a_slow_open_does_not_replace_a_newer_one() {
        let state = state();
        let slow = state.begin("main");
        let fast = state.begin("main");
        assert!(state.commit("main", doc(fast, "new.md", vec![], "new.png")));
        assert!(!state.commit("main", doc(slow, "old.md", vec![], "old.png")));
        assert_eq!(state.image("main", "/0"), Some(PathBuf::from("new.png")));
    }

    #[test]
    fn a_window_reaches_only_its_own_images() {
        let state = state();
        let v = state.begin("main");
        state.commit("main", doc(v, "a.md", vec![], "a.png"));
        assert_eq!(state.image("main", "/1/0"), Some(PathBuf::from("a.png")));
        assert_eq!(state.image("doc-1", "/0"), None);
        state.remove("main");
        assert_eq!(state.image("main", "/0"), None);
    }

    #[test]
    fn a_closed_window_is_not_brought_back_by_a_late_open() {
        let state = state();
        let v = state.begin("main");
        state.remove("main");
        assert!(!state.commit("main", doc(v, "a.md", vec![], "a.png")));
    }

    #[test]
    fn initial_path_belongs_to_one_window() {
        let state = state();
        state.set_initial_path("doc-1", "a.md".into());
        assert_eq!(state.initial_path("doc-1").as_deref(), Some("a.md"));
        assert_eq!(state.initial_path("main"), None);
    }

    #[test]
    fn allowing_once_covers_one_document_in_one_window() {
        let state = state();
        let jobs = vec![
            job("dg-0", DiagramKind::Pikchr, "box"),
            job("dg-1", DiagramKind::Tikz, r"\draw (0,0)--(1,1);"),
        ];
        let version = open(&state, "main", "a.md", jobs);
        let s = Settings::default();
        assert!(!state.tikz_allowed("main", &s, Path::new("a.md")));

        let jobs = state
            .allow_tikz("main", Path::new("a.md"), version, false)
            .unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].id, "dg-1");

        assert!(state.tikz_allowed("main", &s, Path::new("a.md")));
        assert!(!state.tikz_allowed("main", &s, Path::new("b.md")));
        assert!(!state.tikz_allowed("doc-1", &s, Path::new("a.md")));
        assert!(state.settings.read().tikz_trusted_docs.is_empty());
    }

    /// A window showing `a.md`, whose TikZ was let run once.
    fn allowed_once() -> (AppState, Vec<DiagramJob>) {
        let state = state();
        let jobs = vec![job("dg-0", DiagramKind::Tikz, r"\draw (0,0)--(1,1);")];
        let version = open(&state, "main", "a.md", jobs.clone());
        state
            .allow_tikz("main", Path::new("a.md"), version, false)
            .unwrap();
        (state, jobs)
    }

    fn still_allowed(state: &AppState) -> bool {
        state.tikz_allowed("main", &Settings::default(), Path::new("a.md"))
    }

    #[test]
    fn allowing_once_ends_when_the_window_shows_another_document() {
        let (state, jobs) = allowed_once();
        open(&state, "main", "b.md", vec![]);
        open(&state, "main", "a.md", jobs);
        assert!(!still_allowed(&state));
    }

    #[test]
    fn allowing_once_ends_when_the_file_changes_on_disk() {
        let (state, _jobs) = allowed_once();
        state.file_changed("main", Path::new("b.md"));
        state.file_changed("doc-1", Path::new("a.md"));
        assert!(still_allowed(&state));
        state.file_changed("main", Path::new("a.md"));
        assert!(!still_allowed(&state));
    }

    // In case no watcher saw the change.
    #[test]
    fn allowing_once_ends_when_a_reload_brings_other_tikz() {
        let (state, jobs) = allowed_once();
        open(&state, "main", "a.md", jobs);
        assert!(still_allowed(&state), "nothing changed");

        let other = job("dg-0", DiagramKind::Tikz, r"\draw (0,0)--(2,2);");
        open(&state, "main", "a.md", vec![other]);
        assert!(!still_allowed(&state));
    }

    #[test]
    fn allowing_always_is_saved() {
        let state = state();
        let version = open(&state, "main", "a.md", vec![]);
        state
            .allow_tikz("main", Path::new("a.md"), version, true)
            .unwrap();
        let s = state.settings.read();
        assert_eq!(s.tikz_trusted_docs, ["a.md"]);
        assert!(state.tikz_allowed("doc-1", &s, Path::new("a.md")));
    }

    #[test]
    fn allowing_needs_an_open_document() {
        assert!(
            state()
                .allow_tikz("main", Path::new("a.md"), 1, false)
                .is_err()
        );
    }

    // The frontend may still show what the backend has already moved on from.
    #[test]
    fn consent_is_only_for_the_document_and_version_on_screen() {
        let state = state();
        let shown = open(&state, "main", "x.md", vec![]);
        let now = open(&state, "main", "a.md", vec![]);
        for (path, version) in [("x.md", shown), ("a.md", shown), ("x.md", now)] {
            for always in [false, true] {
                assert!(
                    state
                        .allow_tikz("main", Path::new(path), version, always)
                        .is_err(),
                    "{path} {version}"
                );
            }
        }
        let s = state.settings.read();
        assert!(s.tikz_trusted_docs.is_empty());
        assert!(!state.tikz_allowed("main", &s, Path::new("a.md")));
        assert!(!state.tikz_allowed("main", &s, Path::new("x.md")));
    }

    #[test]
    fn only_what_the_shown_document_links_to_may_be_opened() {
        let dir = tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            fs::write(&path, "").unwrap();
            path
        };
        let (a, b, x) = (file("a.md"), file("b.md"), file("x.txt"));
        let from = a.to_str().unwrap();
        let state = state();
        open(&state, "main", from, vec![]);
        open(&state, "doc-1", b.to_str().unwrap(), vec![]);
        assert!(!state.linked("main", &x));

        // Asked for a document this window does not show.
        state.resolve_link("doc-1", from, "x.txt");
        assert!(!state.linked("doc-1", &x));

        let LinkTarget::Other { path } = state.resolve_link("main", from, "x.txt") else {
            panic!("not a file link");
        };
        assert!(state.linked("main", Path::new(&path)));
        assert!(!state.linked("doc-1", Path::new(&path)));

        // Reading the same document again keeps it; another one does not.
        open(&state, "main", from, vec![]);
        assert!(state.linked("main", Path::new(&path)));
        open(&state, "main", b.to_str().unwrap(), vec![]);
        assert!(!state.linked("main", Path::new(&path)));
    }

    #[test]
    fn an_exported_pdf_may_be_opened_even_after_leaving_the_document() {
        let state = state();
        open(&state, "main", "a.md", vec![]);
        let out = Path::new("D:/d/a.pdf");
        assert!(!state.linked("main", out));
        state.note_exported("main", out);
        open(&state, "main", "b.md", vec![]);
        assert!(state.linked("main", out));
        assert!(!state.linked("doc-1", out));
    }

    #[test]
    fn only_a_pdf_is_written() {
        for good in ["D:/d/a.pdf", "D:/d/A.PDF"] {
            assert_eq!(check_pdf_path(Path::new(good)), Ok(()), "{good}");
        }
        for bad in ["D:/d/a.md", "D:/d/pdf", "D:/d/a.pdf.exe", "a.pdf", ""] {
            assert!(check_pdf_path(Path::new(bad)).is_err(), "{bad}");
        }
    }

    struct Exported {
        /// The folder and name the dialog was given.
        offered: Option<(PathBuf, String)>,
        written: Vec<PathBuf>,
        outcome: Result<Option<String>, String>,
    }

    /// Runs an export whose dialog answers `answer`.
    fn export(state: &AppState, answer: Option<&str>, meanwhile: impl FnOnce()) -> Exported {
        let (mut offered, mut written) = (None, Vec::new());
        let outcome = tauri::async_runtime::block_on(state.export(
            "main",
            |dir, name| {
                offered = Some((dir, name));
                meanwhile();
                std::future::ready(answer.map(PathBuf::from))
            },
            |path| {
                written.push(path);
                std::future::ready(Ok(()))
            },
        ));
        Exported {
            offered,
            written,
            outcome,
        }
    }

    #[test]
    fn export_offers_the_documents_name_and_writes_the_chosen_file() {
        let state = state();
        open(&state, "main", "D:/我的 文件/a.b.md", vec![]);
        let done = export(&state, Some("D:/out/c.pdf"), || {});
        assert_eq!(
            done.offered,
            Some((PathBuf::from("D:/我的 文件"), "a.b.pdf".into()))
        );
        assert_eq!(done.written, [PathBuf::from("D:/out/c.pdf")]);
        assert_eq!(done.outcome, Ok(Some("D:/out/c.pdf".into())));
        assert!(state.linked("main", Path::new("D:/out/c.pdf")));
    }

    #[test]
    fn a_cancelled_export_writes_nothing() {
        let state = state();
        open(&state, "main", "D:/d/a.md", vec![]);
        let done = export(&state, None, || {});
        assert!(done.written.is_empty());
        assert_eq!(done.outcome, Ok(None));
    }

    #[test]
    fn export_writes_nothing_but_a_pdf_of_the_document_asked_about() {
        let state = state();
        let done = export(&state, Some("D:/d/x.pdf"), || {});
        assert_eq!((done.offered, done.written.len()), (None, 0));
        assert!(done.outcome.is_err());

        open(&state, "main", "D:/d/a.md", vec![]);
        let done = export(&state, Some("D:/d/x.txt"), || {});
        assert!(done.written.is_empty() && done.outcome.is_err());

        let done = export(&state, Some("D:/d/x.pdf"), || {
            open(&state, "main", "D:/d/b.md", vec![]);
        });
        assert!(done.written.is_empty());
        assert_eq!(done.outcome, Err("畫面上的文件已變更，未匯出 PDF".into()));
    }

    fn results(
        state: &AppState,
        version: u64,
        jobs: Vec<DiagramJob>,
    ) -> (Receiver<DiagramReady>, TempDir) {
        let dir = tempdir().unwrap();
        let env = DiagramEnv {
            settings: Settings::default(),
            doc_dir: dir.path().to_path_buf(),
            cache: Cache::new(None),
            tikz_allowed: false,
        };
        let (tx, rx) = channel();
        state.dispatch("main", version, jobs, env, move |ready| {
            let _ = tx.send(ready);
        });
        (rx, dir)
    }

    #[test]
    fn dispatch_reports_each_job() {
        let state = state();
        let jobs = vec![
            job("dg-0", DiagramKind::Pikchr, r#"box "A""#),
            job("dg-1", DiagramKind::Tikz, "x"),
        ];
        let version = open(&state, "main", "a.md", jobs.clone());
        let (rx, _dir) = results(&state, version, jobs);
        let mut ready: Vec<DiagramReady> = rx.iter().collect();
        ready.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(ready.len(), 2);
        assert!(ready[0].svg.as_ref().unwrap().starts_with("<svg"));
        assert_eq!(ready[0].error, None);
        assert_eq!(
            serde_json::to_string(&ready[1]).unwrap(),
            r#"{"version":1,"id":"dg-1","svg":null,"error":{"type":"consentRequired"}}"#
        );
    }

    #[test]
    fn dispatch_drops_jobs_of_an_older_version() {
        let state = state();
        let jobs = vec![job("dg-0", DiagramKind::Pikchr, "box")];
        let old = open(&state, "main", "a.md", jobs.clone());
        open(&state, "main", "a.md", jobs.clone());
        let (rx, _dir) = results(&state, old, jobs);
        assert!(rx.iter().next().is_none());
    }

    fn linked(href: &str) -> (LinkTarget, PathBuf, TempDir) {
        let root = tempdir().unwrap();
        let docs = root.path().join("我的 文件");
        fs::create_dir_all(docs.join("sub")).unwrap();
        for file in [
            "guide.md",
            "我的 文件/a b.MARKDOWN",
            "我的 文件/x.txt",
            "我的 文件/index.md",
        ] {
            fs::write(root.path().join(file), "").unwrap();
        }
        let from = docs.join("index.md").to_str().unwrap().to_string();
        let base = root.path().to_path_buf();
        (link_target(&from, href), base, root)
    }

    fn text(path: PathBuf) -> String {
        path.to_str().unwrap().to_string()
    }

    #[test]
    fn resolve_link_markdown_with_fragment() {
        for href in ["../guide.md#安裝", "../guide.md#%E5%AE%89%E8%A3%9D"] {
            let (target, root, _keep) = linked(href);
            assert_eq!(
                target,
                LinkTarget::Markdown {
                    path: text(root.join("guide.md")),
                    fragment: Some("安裝".into())
                }
            );
        }
    }

    #[test]
    fn resolve_link_percent_encoded() {
        let (target, root, _keep) = linked("a%20b.MARKDOWN");
        assert_eq!(
            target,
            LinkTarget::Markdown {
                path: text(root.join("我的 文件").join("a b.MARKDOWN")),
                fragment: None
            }
        );
    }

    #[test]
    fn resolve_link_missing() {
        let (target, root, _keep) = linked("gone.md#x");
        assert_eq!(
            target,
            LinkTarget::Missing {
                path: text(root.join("我的 文件").join("gone.md"))
            }
        );
    }

    #[test]
    fn resolve_link_other() {
        for name in ["x.txt", "sub"] {
            let (target, root, _keep) = linked(name);
            assert_eq!(
                target,
                LinkTarget::Other {
                    path: text(root.join("我的 文件").join(name))
                }
            );
        }
    }

    // Touching a `//host/share` path makes Windows contact that host. A `//?/`
    // path to a real file stands in.
    #[cfg(windows)]
    #[test]
    fn resolve_link_never_looks_up_network_paths() {
        let dir = tempdir().unwrap();
        let file = dir.path().join("a.md");
        fs::write(&file, "").unwrap();
        let path = file.to_str().unwrap().replace('\\', "/");
        for prefix in ["//%3F/", "%5C%5C%3F%5C", "/%5C%3F/"] {
            let href = format!("{prefix}{path}");
            let target = link_target(&text(file.clone()), &href);
            assert!(
                matches!(target, LinkTarget::Missing { .. }),
                "{href}: {target:?}"
            );
        }
    }

    #[test]
    fn link_targets_serialize_with_a_camel_case_tag() {
        let target = LinkTarget::Markdown {
            path: "a".into(),
            fragment: None,
        };
        assert_eq!(
            serde_json::to_string(&target).unwrap(),
            r#"{"type":"markdown","path":"a","fragment":null}"#
        );
    }
}
