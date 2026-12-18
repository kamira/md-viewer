//! Tauri commands, the events they send, and the state behind them.

use std::collections::{HashMap, HashSet};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use percent_encoding::percent_decode_str;
use serde::Serialize;
use tauri::{AppHandle, Emitter, EventTarget, Manager, State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::diagrams::cache::Cache;
use crate::diagrams::{DiagramEnv, DiagramError, render_job};
use crate::document::{read_markdown, word_count};
use crate::error::AppError;
use crate::files::{self, Action};
use crate::images::{self, BlockedImage, Image, Load as ImageLoad};
use crate::limits::MAX_DIAGRAM_BYTES;
use crate::pdf;
use crate::render::{
    DiagramJob, DiagramKind, RenderCtx, TocEntry, TooComplex, render, render_plain,
};
use crate::settings::{self, Language, Settings, Theme};
use crate::watch::{self, WatchHandle};

/// How many diagrams are drawn at a time, across all tabs and windows.
const WORKERS: usize = 4;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Nothing guarded here can be left half updated by a panic.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

type Load = dyn Fn() -> Settings + Send + Sync;
type Save = dyn Fn(&Settings) -> io::Result<()> + Send + Sync;

/// The one way to the settings file, so that two tabs cannot interleave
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

/// What a tab shows.
pub struct OpenDoc {
    pub version: u64,
    /// The secret part of this open's image URLs.
    pub token: String,
    pub path: PathBuf,
    pub jobs: Vec<DiagramJob>,
    pub images: Vec<Image>,
    /// The large diagrams the user asked to draw.
    pub released: HashSet<String>,
    pub watcher: Option<WatchHandle>,
}

impl OpenDoc {
    /// Whether the job may be drawn: it is small, or the user asked for it.
    fn may_draw(&self, job: &DiagramJob) -> bool {
        !job.large() || self.released.contains(&job.id)
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct DiagramReady {
    pub tab: u64,
    pub version: u64,
    pub id: String,
    pub svg: Option<String>,
    pub error: Option<DiagramError>,
}

/// A tab: the window's label and the number the window's page gave the tab.
pub type TabKey = (String, u64);

pub fn key(label: &str, tab: u64) -> TabKey {
    (label.to_string(), tab)
}

/// Everything kept for one tab. Each rule that v0.1.0 held per window holds
/// per tab: nothing here is shared with another tab, even one showing the same
/// file.
#[derive(Default)]
struct TabState {
    doc: Option<OpenDoc>,
    /// Documents whose TikZ the user let run once.
    tikz_once: HashSet<PathBuf>,
    /// The files that links of the shown document were resolved to: all that
    /// `open_file` may touch.
    linked: HashSet<PathBuf>,
    /// The PDF files written for this tab, which `open_file` may open too.
    exported: HashSet<PathBuf>,
}

type Tabs = Arc<Mutex<HashMap<TabKey, TabState>>>;

fn shown_version(tabs: &Tabs, tab: &TabKey) -> Option<u64> {
    lock(tabs).get(tab)?.doc.as_ref().map(|d| d.version)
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
    tabs: Tabs,
    /// Tabs the page closed; they stay closed until the page starts over.
    closed: Mutex<HashSet<TabKey>>,
    /// Files a window is to open as tabs: from the command line, or from a
    /// second launch, until its page asks for them.
    pending: Mutex<HashMap<String, Vec<String>>>,
    /// One count for the whole application, so a version names one document
    /// in one tab.
    versions: AtomicU64,
    pool: Pool,
}

impl AppState {
    pub fn new(settings: SettingsStore) -> Self {
        AppState {
            settings,
            tabs: Tabs::default(),
            closed: Mutex::default(),
            pending: Mutex::default(),
            versions: AtomicU64::new(0),
            pool: Pool::new(WORKERS),
        }
    }

    pub fn queue_paths(&self, label: &str, paths: Vec<String>) {
        lock(&self.pending)
            .entry(label.into())
            .or_default()
            .extend(paths);
    }

    /// The files the window is to open, each handed out once.
    pub fn take_paths(&self, label: &str) -> Vec<String> {
        lock(&self.pending).remove(label).unwrap_or_default()
    }

    /// The version number for a document about to be opened in the tab, or
    /// nothing if the tab was closed: an open that lost the race with closing
    /// its tab must not bring the tab's state back.
    pub fn begin(&self, tab: &TabKey) -> Option<u64> {
        let closed = lock(&self.closed);
        if closed.contains(tab) {
            return None;
        }
        lock(&self.tabs).entry(tab.clone()).or_default();
        Some(self.versions.fetch_add(1, Ordering::Relaxed) + 1)
    }

    /// Makes `doc` what the tab shows, unless an open begun later got there
    /// first.
    pub fn commit(&self, tab: &TabKey, doc: OpenDoc) -> bool {
        let mut tabs = lock(&self.tabs);
        // No entry means the tab was closed meanwhile.
        let Some(state) = tabs.get_mut(tab) else {
            return false;
        };
        if state.doc.as_ref().is_some_and(|d| d.version > doc.version) {
            return false;
        }
        if let Some(shown) = &state.doc {
            if shown.path != doc.path {
                state.linked.clear();
                state.tikz_once.clear();
            } else if !tikz_sources(&shown.jobs).eq(tikz_sources(&doc.jobs)) {
                state.tikz_once.clear();
            }
        }
        state.doc = Some(doc);
        true
    }

    /// Where a link leads. A file link of the tab's document is remembered,
    /// for this tab only.
    pub fn resolve_link(&self, tab: &TabKey, from: &str, href: &str) -> LinkTarget {
        let target = link_target(from, href);
        if let LinkTarget::Other { path } = &target
            && let Some(state) = lock(&self.tabs).get_mut(tab)
            && state
                .doc
                .as_ref()
                .is_some_and(|d| d.path == Path::new(from))
        {
            state.linked.insert(path.into());
        }
        target
    }

    /// Whether a link of the document the tab shows led to `path`, or the tab
    /// exported it.
    pub fn linked(&self, tab: &TabKey, path: &Path) -> bool {
        lock(&self.tabs)
            .get(tab)
            .is_some_and(|t| t.linked.contains(path) || t.exported.contains(path))
    }

    pub fn note_exported(&self, tab: &TabKey, path: &Path) {
        if let Some(state) = lock(&self.tabs).get_mut(tab) {
            state.exported.insert(path.into());
        }
    }

    fn shown_path(&self, tab: &TabKey) -> Option<PathBuf> {
        Some(lock(&self.tabs).get(tab)?.doc.as_ref()?.path.clone())
    }

    /// Exports the tab's document: `ask` gets the folder and the file name to
    /// offer, and `write` only the file that was chosen there.
    pub async fn export<A, W>(
        &self,
        tab: &TabKey,
        ask: impl FnOnce(PathBuf, String) -> A,
        write: impl FnOnce(PathBuf) -> W,
    ) -> Result<Option<String>, AppError>
    where
        A: Future<Output = Option<PathBuf>>,
        W: Future<Output = Result<(), AppError>>,
    {
        let doc = self.shown_path(tab).ok_or(AppError::NoDocument)?;
        let dir = doc.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut name = doc.file_stem().unwrap_or_default().to_os_string();
        name.push(".pdf");
        let Some(path) = ask(dir, name.to_string_lossy().into_owned()).await else {
            return Ok(None);
        };
        // The dialog can stay open for long.
        if self.shown_path(tab) != Some(doc) {
            return Err(AppError::ExportOutdated);
        }
        check_pdf_path(&path)?;
        write(path.clone()).await?;
        self.note_exported(tab, &path);
        Ok(Some(path.to_string_lossy().into_owned()))
    }

    /// Whether `path`, one of the recent files, still exists; a missing one
    /// leaves the list. A path not in the list is never looked at.
    pub fn check_recent(&self, path: &str) -> bool {
        if !self.settings.read().recent_files.iter().any(|p| p == path) {
            return false;
        }
        if Path::new(path).is_file() {
            return true;
        }
        // Like `open_document`, a list that cannot be saved stops nothing.
        if let Err(e) = self
            .settings
            .modify(|s| s.recent_files.retain(|p| p != path))
        {
            eprintln!("cannot save the recent files: {e}");
        }
        false
    }

    pub fn clear_recent(&self) -> Result<(), AppError> {
        self.settings
            .modify(|s| s.recent_files.clear())
            .map_err(AppError::settings_not_saved)
    }

    /// The watched file at `path` was written, replaced or removed.
    pub fn file_changed(&self, tab: &TabKey, path: &Path) {
        // "Run once" was for the text the user was looking at.
        if let Some(state) = lock(&self.tabs).get_mut(tab) {
            state.tikz_once.remove(path);
        }
    }

    /// The image an `mdimg` URL path of the window names: the tab comes first
    /// in the path, and only that tab's list is read. One held back is not
    /// given.
    pub fn image(&self, label: &str, uri_path: &str) -> Option<Image> {
        let (tab, rest) = images::split_tab(uri_path)?;
        let tabs = lock(&self.tabs);
        let doc = tabs.get(&key(label, tab))?.doc.as_ref()?;
        images::lookup(&doc.images, &doc.token, rest).cloned()
    }

    /// The user asked for an image that was held back. `version` says which
    /// document they were looking at.
    pub fn allow_image(&self, tab: &TabKey, version: u64, index: usize) -> Result<(), AppError> {
        let mut tabs = lock(&self.tabs);
        let doc = tabs
            .get_mut(tab)
            .and_then(|t| t.doc.as_mut())
            .ok_or(AppError::NoDocument)?;
        if doc.version != version {
            return Err(AppError::Outdated);
        }
        let image = doc.images.get_mut(index).ok_or(AppError::Outdated)?;
        if matches!(image.load, ImageLoad::Blocked(_)) {
            image.load = ImageLoad::UserAllowed;
        }
        Ok(())
    }

    /// The user asked for a large diagram: returns its job to draw, if there
    /// is one by that id that waited for them.
    pub fn release_diagram(
        &self,
        tab: &TabKey,
        version: u64,
        id: &str,
    ) -> Result<Option<DiagramJob>, AppError> {
        let mut tabs = lock(&self.tabs);
        let doc = tabs
            .get_mut(tab)
            .and_then(|t| t.doc.as_mut())
            .ok_or(AppError::NoDocument)?;
        if doc.version != version {
            return Err(AppError::Outdated);
        }
        let Some(job) = doc.jobs.iter().find(|job| job.id == id && job.large()) else {
            return Ok(None);
        };
        let job = job.clone();
        // Asked once; a second click finds it drawn or on its way.
        if !doc.released.insert(job.id.clone()) {
            return Ok(None);
        }
        Ok(Some(job))
    }

    /// Forgets the tab, which also stops watching its file, for good.
    pub fn close_tab(&self, tab: &TabKey) {
        // Same order as `begin`, so no open slips in between.
        let mut closed = lock(&self.closed);
        closed.insert(tab.clone());
        lock(&self.tabs).remove(tab);
    }

    /// The window's page started (again): the tabs of an earlier page are gone,
    /// and their numbers free.
    pub fn reset_window(&self, label: &str) {
        let mut closed = lock(&self.closed);
        closed.retain(|(window, _)| window != label);
        lock(&self.tabs).retain(|(window, _), _| window != label);
    }

    pub fn remove_window(&self, label: &str) {
        self.reset_window(label);
        lock(&self.pending).remove(label);
    }

    /// Whether TeX may run for `doc` in this tab.
    pub fn tikz_allowed(&self, tab: &TabKey, settings: &Settings, doc: &Path) -> bool {
        settings::is_tikz_trusted(settings, doc)
            || lock(&self.tabs)
                .get(tab)
                .is_some_and(|t| t.tikz_once.contains(doc))
    }

    /// Records the user's consent for the tab's document and returns what to
    /// draw again: its TikZ jobs. `path` and `version` say which document the
    /// user was looking at; the consent is for no other.
    pub fn allow_tikz(
        &self,
        tab: &TabKey,
        path: &Path,
        version: u64,
        always: bool,
    ) -> Result<Vec<DiagramJob>, AppError> {
        // One lock, so consent goes to the document whose jobs are returned.
        let jobs = {
            let mut tabs = lock(&self.tabs);
            let state = tabs.get_mut(tab).ok_or(AppError::NoDocument)?;
            let doc = state.doc.as_ref().ok_or(AppError::NoDocument)?;
            if doc.version != version || doc.path != path {
                return Err(AppError::TikzOutdated);
            }
            // A large one waits until the user asks for it.
            let jobs: Vec<DiagramJob> = doc
                .jobs
                .iter()
                .filter(|job| matches!(job.kind, DiagramKind::Tikz) && doc.may_draw(job))
                .cloned()
                .collect();
            if !always {
                state.tikz_once.insert(path.to_path_buf());
            }
            jobs
        };
        if always {
            self.settings
                .modify(|s| settings::trust_tikz(s, path))
                .map_err(AppError::settings_not_saved)?;
        }
        Ok(jobs)
    }

    /// Draws `jobs` in the background and hands each result to `emit`, skipping
    /// those the tab no longer shows.
    pub fn dispatch(
        &self,
        tab: &TabKey,
        version: u64,
        jobs: Vec<DiagramJob>,
        env: DiagramEnv,
        emit: impl Fn(DiagramReady) + Send + Sync + 'static,
    ) {
        let env = Arc::new(env);
        let emit = Arc::new(emit);
        for job in jobs {
            let (env, emit) = (env.clone(), emit.clone());
            let (tabs, tab) = (self.tabs.clone(), tab.clone());
            let number = tab.1;
            let current = move || shown_version(&tabs, &tab) == Some(version);
            self.pool.run(move || {
                if !current() {
                    return;
                }
                let ready = draw(number, version, &job, &env);
                if current() {
                    emit(ready);
                }
            });
        }
    }

    fn diagram_env(&self, tab: &TabKey, doc: &Path) -> DiagramEnv {
        let settings = self.settings.read();
        DiagramEnv {
            tikz_allowed: self.tikz_allowed(tab, &settings, doc),
            doc_dir: doc.parent().map(Path::to_path_buf).unwrap_or_default(),
            cache: Cache::new(Cache::default_dir()),
            settings,
        }
    }
}

fn draw(tab: u64, version: u64, job: &DiagramJob, env: &DiagramEnv) -> DiagramReady {
    // A panic must not take a worker with it, or leave the frontend waiting.
    let result = catch_unwind(AssertUnwindSafe(|| render_job(job, env)))
        .unwrap_or(Err(DiagramError::Crashed));
    let (svg, error) = match result {
        Ok(svg) => (Some(svg), None),
        Err(error) => (None, Some(error)),
    };
    DiagramReady {
        tab,
        version,
        id: job.id.clone(),
        svg,
        error,
    }
}

/// Draws for one tab and sends its window, and only it, the results, marked
/// with the tab.
fn send_diagrams(app: &AppHandle, tab: &TabKey, version: u64, doc: &Path, jobs: Vec<DiagramJob>) {
    let state = app.state::<AppState>();
    let env = state.diagram_env(tab, doc);
    let (app, target) = (app.clone(), tab.0.clone());
    state.dispatch(tab, version, jobs, env, move |ready| {
        // Fails only if the window is gone.
        let _ = app.emit_to(EventTarget::webview_window(&target), "diagram-ready", ready);
    });
}

#[derive(Serialize, Clone)]
struct DocumentChanged {
    tab: u64,
    path: String,
}

/// The document's page: rendered, or with `plain` its text as it is. A document
/// that nests too deeply fails with `tooDeep`, and the page offers its text.
#[tauri::command]
pub async fn open_document(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    path: String,
    plain: Option<bool>,
) -> Result<DocumentPayload, AppError> {
    let plain = plain.unwrap_or(false);
    // Not `canonicalize`: its `\\?\` paths confuse the external tools.
    let path = std::path::absolute(&path).map_err(|e| AppError::CannotRead {
        detail: e.to_string(),
    })?;
    let shown = path.to_string_lossy().into_owned();
    let tab_key = key(window.label(), tab);
    let version = state.begin(&tab_key).ok_or(AppError::TabClosed)?;

    // Watching starts before reading, so no save falls in between.
    let watcher = {
        let (window, path, tab_key) = (window.clone(), shown.clone(), tab_key.clone());
        watch::watch(PathBuf::from(&shown), move || {
            window
                .state::<AppState>()
                .file_changed(&tab_key, Path::new(&path));
            let _ = window.emit_to(
                EventTarget::webview_window(window.label()),
                "document-changed",
                DocumentChanged {
                    tab,
                    path: path.clone(),
                },
            );
        })
        // Without a watcher the document can still be read.
        .ok()
    };

    let token = images::new_token();
    let image_url_base = images::url_base(tab, &token);
    let file = path.clone();
    let (rendered, words) = tauri::async_runtime::spawn_blocking(move || {
        let text = read_markdown(&file)?;
        let ctx = RenderCtx {
            doc_dir: file.parent().map(Path::to_path_buf).unwrap_or_default(),
            image_url_base,
        };
        let rendered = if plain {
            render_plain(&text)
        } else {
            render(&text, &ctx).map_err(|too| match too {
                TooComplex::Deep { depth } => AppError::TooDeep { depth },
                TooComplex::Large { elements } => AppError::TooLarge { elements },
            })?
        };
        Ok::<_, AppError>((rendered, word_count(&text)))
    })
    .await
    .map_err(|e| AppError::CannotShow {
        detail: e.to_string(),
    })??;

    let title = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| shown.clone());
    let payload = DocumentPayload {
        path: shown.clone(),
        title: title.clone(),
        blocked_images: rendered.blocked_images(),
        html: rendered.html,
        toc: rendered.toc,
        version,
        frontend_diagrams: rendered.frontend_diagrams,
        backend_diagrams: rendered.jobs.len(),
        word_count: words,
        plain,
        diagram_limit: MAX_DIAGRAM_BYTES,
    };

    // A superseded open changes nothing; the frontend drops its older version.
    let current = state.commit(
        &tab_key,
        OpenDoc {
            version,
            token,
            path: path.clone(),
            jobs: rendered.jobs.clone(),
            images: rendered.images,
            released: HashSet::new(),
            watcher,
        },
    );
    if current {
        // A large diagram waits until the user asks for it.
        let jobs = rendered.jobs.into_iter().filter(|j| !j.large()).collect();
        send_diagrams(window.app_handle(), &tab_key, version, &path, jobs);
        // It does not keep the document from being shown.
        if let Err(e) = state.settings.modify(|s| settings::push_recent(s, &shown)) {
            eprintln!("cannot save the recent files: {e}");
        }
    }
    Ok(payload)
}

/// Lets the TikZ of the tab's document run, once or from now on, and draws it.
#[tauri::command]
pub fn allow_tikz(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    path: String,
    version: u64,
    always: bool,
) -> Result<(), AppError> {
    let tab = key(window.label(), tab);
    let path = PathBuf::from(path);
    let jobs = state.allow_tikz(&tab, &path, version, always)?;
    send_diagrams(window.app_handle(), &tab, version, &path, jobs);
    Ok(())
}

/// Loads an image of the tab's document that was held back for its size.
#[tauri::command]
pub fn allow_image(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    version: u64,
    index: usize,
) -> Result<(), AppError> {
    state.allow_image(&key(window.label(), tab), version, index)
}

/// Draws a diagram of the tab's document that waited for its size.
#[tauri::command]
pub fn draw_large_diagram(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    version: u64,
    id: String,
) -> Result<(), AppError> {
    let tab = key(window.label(), tab);
    if let Some(job) = state.release_diagram(&tab, version, &id)? {
        let path = state.shown_path(&tab).ok_or(AppError::NoDocument)?;
        send_diagrams(window.app_handle(), &tab, version, &path, vec![job]);
    }
    Ok(())
}

/// The tab is closed: forget what it showed, its links, consents and exports,
/// and stop watching its file.
#[tauri::command]
pub fn close_tab(window: WebviewWindow, state: State<'_, AppState>, tab: u64) {
    state.close_tab(&key(window.label(), tab));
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
    language: Option<Language>,
) -> Result<(), AppError> {
    state
        .settings
        .modify(|s| {
            s.theme = theme.unwrap_or(s.theme);
            s.language = language.unwrap_or(s.language);
            s.toc_width = toc_width.unwrap_or(s.toc_width);
            s.toc_visible = toc_visible.unwrap_or(s.toc_visible);
        })
        .map_err(AppError::settings_not_saved)
}

/// Whether a recent file still exists; one that does not leaves the list.
#[tauri::command]
pub fn check_recent(state: State<'_, AppState>, path: String) -> bool {
    state.check_recent(&path)
}

#[tauri::command]
pub fn clear_recent(state: State<'_, AppState>) -> Result<(), AppError> {
    state.clear_recent()
}

/// Opens the settings file in the user's editor, writing it first if needed.
#[tauri::command]
pub fn open_settings_file(state: State<'_, AppState>) -> Result<(), AppError> {
    let path = settings::settings_path();
    state
        .settings
        .create_if_missing(&path)
        .map_err(AppError::settings_not_saved)?;
    tauri_plugin_opener::open_path(&path, None::<&str>).map_err(|e| AppError::SettingsNotOpened {
        detail: e.to_string(),
    })
}

/// The page starts: forget the tabs of an earlier page of this window.
#[tauri::command]
pub fn reset_tabs(window: WebviewWindow, state: State<'_, AppState>) {
    state.reset_window(window.label());
}

/// The files this window is to open as tabs: from the command line, and from
/// later launches. Each is handed out once.
#[tauri::command]
pub fn take_open_paths(window: WebviewWindow, state: State<'_, AppState>) -> Vec<String> {
    state.take_paths(window.label())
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
    /// The images the page shows a placeholder for.
    pub blocked_images: Vec<BlockedImage>,
    /// The page is the document's text as it is.
    pub plain: bool,
    /// The largest diagram source the page draws before the user asks.
    pub diagram_limit: usize,
}

/// Where the link `href` in the document `from` leads.
#[tauri::command]
pub fn resolve_link(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    from: String,
    href: String,
) -> LinkTarget {
    state.resolve_link(&key(window.label(), tab), &from, &href)
}

/// Opens a file the document links to with its program, or only shows it in its
/// folder. Here rather than through the opener's permission, which would let the
/// page open any path at all.
#[tauri::command]
pub fn open_file(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    path: String,
) -> Result<&'static str, AppError> {
    let path = PathBuf::from(path);
    if !state.linked(&key(window.label(), tab), &path) {
        return Err(AppError::NotLinked);
    }
    match files::action_for(&path)? {
        Action::Open(file) => tauri_plugin_opener::open_path(file, None::<&str>)
            .map(|()| "opened")
            .map_err(|e| AppError::CannotOpen {
                detail: e.to_string(),
            }),
        Action::Reveal(file) => tauri_plugin_opener::reveal_item_in_dir(file)
            .map(|()| "revealed")
            .map_err(|e| AppError::CannotReveal {
                detail: e.to_string(),
            }),
    }
}

/// The dialog lets any name be typed; only a PDF gets written.
fn check_pdf_path(path: &Path) -> Result<(), AppError> {
    let pdf = path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("pdf"));
    if pdf && path.is_absolute() {
        Ok(())
    } else {
        Err(AppError::PdfOnly)
    }
}

/// The save dialog's title and file-type name. The page sends the language it
/// shows; `System` does not reach here from it.
fn pdf_dialog_text(language: Language) -> (&'static str, &'static str) {
    match language {
        Language::En => ("Export PDF", "PDF document"),
        Language::ZhTw | Language::System => ("匯出 PDF", "PDF 文件"),
    }
}

/// The user's choice of a file to export to, offered as `name` in `dir`.
async fn ask_pdf_path(
    window: &WebviewWindow,
    language: Language,
    dir: PathBuf,
    name: String,
) -> Option<PathBuf> {
    let (title, file_type) = pdf_dialog_text(language);
    let (chosen, choice) = tokio::sync::oneshot::channel();
    window
        .dialog()
        .file()
        .set_parent(window)
        .set_title(title)
        .add_filter(file_type, &["pdf"])
        .set_directory(dir)
        .set_file_name(name)
        .save_file(move |path| {
            let _ = chosen.send(path);
        });
    choice.await.ok().flatten()?.into_path().ok()
}

/// Writes the page, which shows only `tab`, to a PDF file that the user
/// chooses, and returns its path, or nothing if the user chose none. The page
/// names no path, so it cannot have a file written anywhere else.
#[tauri::command]
pub async fn export_pdf(
    window: WebviewWindow,
    state: State<'_, AppState>,
    tab: u64,
    language: Language,
) -> Result<Option<String>, AppError> {
    // Before asking for a file that could not be written.
    if cfg!(not(windows)) {
        return Err(AppError::Unsupported);
    }
    let window = &window;
    state
        .export(
            &key(window.label(), tab),
            |dir, name| ask_pdf_path(window, language, dir, name),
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
    use std::sync::atomic::{AtomicUsize, Ordering};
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

    /// A document whose image token is its version, so tests can write its URLs.
    fn doc(version: u64, path: &str, jobs: Vec<DiagramJob>, image: &str) -> OpenDoc {
        OpenDoc {
            version,
            token: version.to_string(),
            path: path.into(),
            jobs,
            images: vec![Image {
                path: image.into(),
                bytes: 1,
                dimensions: None,
                load: ImageLoad::Yes,
            }],
            released: HashSet::new(),
            watcher: None,
        }
    }

    fn image_path(state: &AppState, label: &str, uri_path: &str) -> Option<PathBuf> {
        state.image(label, uri_path).map(|image| image.path)
    }

    const T1: u64 = 1;
    const T2: u64 = 2;

    fn tab(n: u64) -> TabKey {
        key("main", n)
    }

    fn open(state: &AppState, tab: &TabKey, path: &str, jobs: Vec<DiagramJob>) -> u64 {
        let version = state.begin(tab).unwrap();
        assert!(state.commit(tab, doc(version, path, jobs, "a.png")));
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
    fn versions_are_unique_across_tabs_and_windows() {
        let state = state();
        assert_eq!(state.begin(&tab(T1)).unwrap(), 1);
        assert_eq!(state.begin(&tab(T2)).unwrap(), 2);
        assert_eq!(state.begin(&tab(T1)).unwrap(), 3);
        assert_eq!(state.begin(&key("other", T1)).unwrap(), 4);
    }

    #[test]
    fn a_slow_open_does_not_replace_a_newer_one() {
        let state = state();
        let slow = state.begin(&tab(T1)).unwrap();
        let fast = state.begin(&tab(T1)).unwrap();
        assert!(state.commit(&tab(T1), doc(fast, "new.md", vec![], "new.png")));
        assert!(!state.commit(&tab(T1), doc(slow, "old.md", vec![], "old.png")));
        assert_eq!(
            image_path(&state, "main", &format!("/{T1}/{fast}/0")),
            Some(PathBuf::from("new.png"))
        );
    }

    #[test]
    fn a_tab_reaches_only_its_own_images() {
        let state = state();
        let va = state.begin(&tab(T1)).unwrap();
        state.commit(&tab(T1), doc(va, "a.md", vec![], "a.png"));
        let vb = state.begin(&tab(T2)).unwrap();
        state.commit(&tab(T2), doc(vb, "b.md", vec![], "b.png"));
        assert_eq!(
            image_path(&state, "main", &format!("/1/{va}/0")),
            Some(PathBuf::from("a.png"))
        );
        assert_eq!(
            image_path(&state, "main", &format!("/2/{vb}/0")),
            Some(PathBuf::from("b.png"))
        );
        // Tab 2 asking with tab 1's version still gets only its own list.
        assert_ne!(
            image_path(&state, "main", &format!("/2/{va}/0")),
            Some(PathBuf::from("a.png"))
        );
        assert_eq!(image_path(&state, "other", &format!("/1/{va}/0")), None);
        assert_eq!(image_path(&state, "main", "/3/1/0"), None);
        // No tab, no image.
        assert_eq!(image_path(&state, "main", "/0"), None);
        assert_eq!(image_path(&state, "main", "/x/1/0"), None);
    }

    /// What a document's own text can put in an image URL: it knows the tab
    /// numbers and versions, but not the token of another open.
    #[test]
    fn a_url_written_into_another_document_cannot_fetch_a_tabs_image() {
        let state = state();
        let va = state.begin(&tab(T1)).unwrap();
        let mut a = doc(va, "a.md", vec![], "a.png");
        a.token = images::new_token();
        let token = a.token.clone();
        state.commit(&tab(T1), a);
        let vb = state.begin(&tab(T2)).unwrap();
        state.commit(&tab(T2), doc(vb, "b.md", vec![], "b.png"));
        for path in [
            "/1/0".to_string(),
            format!("/1/{va}/0"),
            format!("/1/{vb}/0"),
            "/1//0".into(),
            "/1/0/0".into(),
            format!("/1/{}/0", token.to_uppercase()),
            format!("/1/{}/0", &token[..31]),
        ] {
            assert_eq!(image_path(&state, "main", &path), None, "{path}");
        }
        assert_eq!(
            image_path(&state, "main", &format!("/1/{token}/0")),
            Some(PathBuf::from("a.png"))
        );
    }

    #[test]
    fn closing_a_tab_drops_its_state() {
        let state = state();
        let jobs = vec![job("dg-0", DiagramKind::Tikz, r"\draw (0,0)--(1,1);")];
        let v1 = open(&state, &tab(T1), "a.md", jobs.clone());
        let v2 = open(&state, &tab(T2), "a.md", jobs);
        state
            .allow_tikz(&tab(T1), Path::new("a.md"), v1, false)
            .unwrap();
        state
            .allow_tikz(&tab(T2), Path::new("a.md"), v2, false)
            .unwrap();
        state.note_exported(&tab(T1), Path::new("D:/d/a.pdf"));
        state.close_tab(&tab(T1));
        let s = Settings::default();
        assert_eq!(image_path(&state, "main", &format!("/1/{v1}/0")), None);
        assert!(!state.linked(&tab(T1), Path::new("D:/d/a.pdf")));
        assert!(!state.tikz_allowed(&tab(T1), &s, Path::new("a.md")));
        assert!(state.tikz_allowed(&tab(T2), &s, Path::new("a.md")));
        assert!(image_path(&state, "main", &format!("/2/{v2}/0")).is_some());
    }

    #[test]
    fn a_closed_tab_is_not_brought_back_by_a_late_open() {
        let state = state();
        let v = state.begin(&tab(T1)).unwrap();
        state.close_tab(&tab(T1));
        assert!(!state.commit(&tab(T1), doc(v, "a.md", vec![], "a.png")));
        assert_eq!(image_path(&state, "main", &format!("/1/{v}/0")), None);
    }

    // An open that starts after its tab was closed, or names a closed tab.
    #[test]
    fn a_closed_tab_cannot_be_opened_again() {
        let state = state();
        open(&state, &tab(T1), "a.md", vec![]);
        state.close_tab(&tab(T1));
        assert_eq!(state.begin(&tab(T1)), None);
        // Another window's tab of the same number is its own.
        assert!(state.begin(&key("other", T1)).is_some());
    }

    #[test]
    fn a_new_page_starts_over_with_no_tabs() {
        let state = state();
        let v = open(&state, &tab(T1), "a.md", vec![]);
        open(&state, &key("other", T1), "b.md", vec![]);
        state.close_tab(&tab(T2));
        state.reset_window("main");
        assert_eq!(image_path(&state, "main", &format!("/1/{v}/0")), None);
        assert!(state.begin(&tab(T1)).is_some());
        assert!(state.begin(&tab(T2)).is_some());
        assert!(image_path(&state, "other", "/1/2/0").is_some());
    }

    #[test]
    fn a_closed_window_takes_all_its_tabs() {
        let state = state();
        let v1 = open(&state, &tab(T1), "a.md", vec![]);
        let v2 = open(&state, &tab(T2), "b.md", vec![]);
        let other = open(&state, &key("other", T1), "c.md", vec![]);
        state.remove_window("main");
        assert_eq!(image_path(&state, "main", &format!("/1/{v1}/0")), None);
        assert_eq!(image_path(&state, "main", &format!("/2/{v2}/0")), None);
        assert!(image_path(&state, "other", &format!("/1/{other}/0")).is_some());
    }

    #[test]
    fn paths_to_open_queue_per_window() {
        let state = state();
        state.queue_paths("main", vec!["a.md".into()]);
        state.queue_paths("main", vec!["b.md".into()]);
        state.queue_paths("other", vec!["c.md".into()]);
        assert_eq!(state.take_paths("main"), ["a.md", "b.md"]);
        assert!(state.take_paths("main").is_empty());
        assert_eq!(state.take_paths("other"), ["c.md"]);
    }

    #[test]
    fn allowing_once_covers_one_document_in_one_tab() {
        let state = state();
        let jobs = vec![
            job("dg-0", DiagramKind::Pikchr, "box"),
            job("dg-1", DiagramKind::Tikz, r"\draw (0,0)--(1,1);"),
        ];
        let version = open(&state, &tab(T1), "a.md", jobs.clone());
        // The same document in another tab.
        let other = open(&state, &tab(T2), "a.md", jobs);
        let s = Settings::default();
        assert!(!state.tikz_allowed(&tab(T1), &s, Path::new("a.md")));

        let jobs = state
            .allow_tikz(&tab(T1), Path::new("a.md"), version, false)
            .unwrap();
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].id, "dg-1");

        assert!(state.tikz_allowed(&tab(T1), &s, Path::new("a.md")));
        assert!(!state.tikz_allowed(&tab(T1), &s, Path::new("b.md")));
        assert!(!state.tikz_allowed(&tab(T2), &s, Path::new("a.md")));
        assert!(!state.tikz_allowed(&key("other", T1), &s, Path::new("a.md")));
        assert!(state.settings.read().tikz_trusted_docs.is_empty());

        // Tab 1's version is not tab 2's consent.
        assert!(
            state
                .allow_tikz(&tab(T2), Path::new("a.md"), version, false)
                .is_err()
        );
        assert!(!state.tikz_allowed(&tab(T2), &s, Path::new("a.md")));
        assert!(
            state
                .allow_tikz(&tab(T2), Path::new("a.md"), other, false)
                .is_ok()
        );
    }

    fn large(id: &str, kind: DiagramKind) -> DiagramJob {
        job(id, kind, &"x".repeat(MAX_DIAGRAM_BYTES + 1))
    }

    #[test]
    fn a_large_diagram_is_drawn_once_the_user_asks() {
        let state = state();
        let jobs = vec![
            job("dg-0", DiagramKind::Pikchr, "box"),
            large("dg-1", DiagramKind::Pikchr),
        ];
        let version = open(&state, &tab(T1), "a.md", jobs);
        // Not for another version, nor a small or unknown job.
        assert_eq!(
            state.release_diagram(&tab(T1), version + 1, "dg-1"),
            Err(AppError::Outdated)
        );
        assert_eq!(state.release_diagram(&tab(T1), version, "dg-0"), Ok(None));
        assert_eq!(state.release_diagram(&tab(T1), version, "dg-9"), Ok(None));
        assert_eq!(
            state.release_diagram(&tab(T2), version, "dg-1"),
            Err(AppError::NoDocument)
        );
        let released = state.release_diagram(&tab(T1), version, "dg-1").unwrap();
        assert_eq!(released.map(|j| j.id), Some("dg-1".to_string()));
        // Asked once is enough.
        assert_eq!(state.release_diagram(&tab(T1), version, "dg-1"), Ok(None));
    }

    #[test]
    fn allowing_tikz_leaves_a_large_one_until_the_user_asks() {
        let state = state();
        let jobs = vec![
            job("dg-0", DiagramKind::Tikz, r"\draw (0,0)--(1,1);"),
            large("dg-1", DiagramKind::Tikz),
        ];
        let version = open(&state, &tab(T1), "a.md", jobs);
        let ids = |jobs: Vec<DiagramJob>| jobs.into_iter().map(|j| j.id).collect::<Vec<_>>();
        let allowed = state.allow_tikz(&tab(T1), Path::new("a.md"), version, false);
        assert_eq!(ids(allowed.unwrap()), ["dg-0"]);
        state.release_diagram(&tab(T1), version, "dg-1").unwrap();
        let allowed = state.allow_tikz(&tab(T1), Path::new("a.md"), version, false);
        assert_eq!(ids(allowed.unwrap()), ["dg-0", "dg-1"]);
    }

    #[test]
    fn a_held_back_image_is_served_once_the_user_asks() {
        let state = state();
        let version = state.begin(&tab(T1)).unwrap();
        let mut d = doc(version, "a.md", vec![], "big.png");
        d.images[0].load = ImageLoad::Blocked(images::Blocked::TooLarge);
        state.commit(&tab(T1), d);
        let url = format!("/{T1}/{version}/0");
        assert_eq!(image_path(&state, "main", &url), None);
        // Only for the document on screen, and an image it has.
        assert_eq!(
            state.allow_image(&tab(T1), version + 1, 0),
            Err(AppError::Outdated)
        );
        assert_eq!(
            state.allow_image(&tab(T1), version, 1),
            Err(AppError::Outdated)
        );
        assert_eq!(
            state.allow_image(&tab(T2), version, 0),
            Err(AppError::NoDocument)
        );
        assert_eq!(image_path(&state, "main", &url), None);

        state.allow_image(&tab(T1), version, 0).unwrap();
        let image = state.image("main", &url).unwrap();
        assert_eq!(image.path, PathBuf::from("big.png"));
        // Of any size: the user asked for it.
        assert_eq!(image.load, ImageLoad::UserAllowed);
        // A new open holds it back again.
        let again = state.begin(&tab(T1)).unwrap();
        let mut d = doc(again, "a.md", vec![], "big.png");
        d.images[0].load = ImageLoad::Blocked(images::Blocked::TooLarge);
        state.commit(&tab(T1), d);
        assert_eq!(
            image_path(&state, "main", &format!("/{T1}/{again}/0")),
            None
        );
    }

    /// Tab 1 showing `a.md`, whose TikZ was let run once.
    fn allowed_once() -> (AppState, Vec<DiagramJob>) {
        let state = state();
        let jobs = vec![job("dg-0", DiagramKind::Tikz, r"\draw (0,0)--(1,1);")];
        let version = open(&state, &tab(T1), "a.md", jobs.clone());
        state
            .allow_tikz(&tab(T1), Path::new("a.md"), version, false)
            .unwrap();
        (state, jobs)
    }

    fn still_allowed(state: &AppState) -> bool {
        state.tikz_allowed(&tab(T1), &Settings::default(), Path::new("a.md"))
    }

    #[test]
    fn allowing_once_ends_when_the_tab_shows_another_document() {
        let (state, jobs) = allowed_once();
        open(&state, &tab(T1), "b.md", vec![]);
        open(&state, &tab(T1), "a.md", jobs);
        assert!(!still_allowed(&state));
    }

    #[test]
    fn allowing_once_ends_when_the_file_changes_on_disk() {
        let (state, _jobs) = allowed_once();
        state.file_changed(&tab(T1), Path::new("b.md"));
        state.file_changed(&tab(T2), Path::new("a.md"));
        assert!(still_allowed(&state));
        state.file_changed(&tab(T1), Path::new("a.md"));
        assert!(!still_allowed(&state));
    }

    // In case no watcher saw the change.
    #[test]
    fn allowing_once_ends_when_a_reload_brings_other_tikz() {
        let (state, jobs) = allowed_once();
        open(&state, &tab(T1), "a.md", jobs);
        assert!(still_allowed(&state), "nothing changed");

        let other = job("dg-0", DiagramKind::Tikz, r"\draw (0,0)--(2,2);");
        open(&state, &tab(T1), "a.md", vec![other]);
        assert!(!still_allowed(&state));
    }

    #[test]
    fn allowing_always_is_saved() {
        let state = state();
        let version = open(&state, &tab(T1), "a.md", vec![]);
        state
            .allow_tikz(&tab(T1), Path::new("a.md"), version, true)
            .unwrap();
        let s = state.settings.read();
        assert_eq!(s.tikz_trusted_docs, ["a.md"]);
        assert!(state.tikz_allowed(&tab(T2), &s, Path::new("a.md")));
    }

    #[test]
    fn allowing_needs_an_open_document() {
        assert!(
            state()
                .allow_tikz(&tab(T1), Path::new("a.md"), 1, false)
                .is_err()
        );
    }

    // The frontend may still show what the backend has already moved on from.
    #[test]
    fn consent_is_only_for_the_document_and_version_on_screen() {
        let state = state();
        let shown = open(&state, &tab(T1), "x.md", vec![]);
        let now = open(&state, &tab(T1), "a.md", vec![]);
        for (path, version) in [("x.md", shown), ("a.md", shown), ("x.md", now)] {
            for always in [false, true] {
                assert!(
                    state
                        .allow_tikz(&tab(T1), Path::new(path), version, always)
                        .is_err(),
                    "{path} {version}"
                );
            }
        }
        let s = state.settings.read();
        assert!(s.tikz_trusted_docs.is_empty());
        assert!(!state.tikz_allowed(&tab(T1), &s, Path::new("a.md")));
        assert!(!state.tikz_allowed(&tab(T1), &s, Path::new("x.md")));
    }

    #[test]
    fn a_link_in_one_tab_does_not_open_what_only_another_tabs_document_links_to() {
        let dir = tempdir().unwrap();
        let file = |name: &str| {
            let path = dir.path().join(name);
            fs::write(&path, "").unwrap();
            path
        };
        let (a, b, x) = (file("a.md"), file("b.md"), file("x.txt"));
        let from = a.to_str().unwrap();
        let state = state();
        open(&state, &tab(T1), from, vec![]);
        open(&state, &tab(T2), b.to_str().unwrap(), vec![]);
        assert!(!state.linked(&tab(T1), &x));

        // Asked for a document this tab does not show.
        state.resolve_link(&tab(T2), from, "x.txt");
        assert!(!state.linked(&tab(T2), &x));

        let LinkTarget::Other { path } = state.resolve_link(&tab(T1), from, "x.txt") else {
            panic!("not a file link");
        };
        assert!(state.linked(&tab(T1), Path::new(&path)));
        assert!(!state.linked(&tab(T2), Path::new(&path)));
        assert!(!state.linked(&key("other", T1), Path::new(&path)));

        // Reading the same document again keeps it; another one does not.
        open(&state, &tab(T1), from, vec![]);
        assert!(state.linked(&tab(T1), Path::new(&path)));
        open(&state, &tab(T1), b.to_str().unwrap(), vec![]);
        assert!(!state.linked(&tab(T1), Path::new(&path)));
    }

    #[test]
    fn an_exported_pdf_may_be_opened_even_after_leaving_the_document() {
        let state = state();
        open(&state, &tab(T1), "a.md", vec![]);
        let out = Path::new("D:/d/a.pdf");
        assert!(!state.linked(&tab(T1), out));
        state.note_exported(&tab(T1), out);
        open(&state, &tab(T1), "b.md", vec![]);
        assert!(state.linked(&tab(T1), out));
        assert!(!state.linked(&tab(T2), out));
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

    #[test]
    fn pdf_dialog_text_follows_the_language() {
        assert_eq!(pdf_dialog_text(Language::ZhTw), ("匯出 PDF", "PDF 文件"));
        assert_eq!(
            pdf_dialog_text(Language::En),
            ("Export PDF", "PDF document")
        );
        // The page resolves the language first; Chinese is the fallback.
        assert_eq!(pdf_dialog_text(Language::System), ("匯出 PDF", "PDF 文件"));
    }

    #[test]
    fn clearing_empties_the_recent_files() {
        let (store, kept) = memory_store();
        let state = AppState::new(store);
        kept.lock().unwrap().recent_files = vec!["a.md".into(), "b.md".into()];
        state.clear_recent().unwrap();
        assert!(kept.lock().unwrap().recent_files.is_empty());
    }

    /// A store whose list is `recent` and whose every save fails; it counts
    /// the saves tried.
    fn locked_store(recent: Vec<String>) -> (SettingsStore, Arc<AtomicUsize>) {
        let saves = Arc::new(AtomicUsize::new(0));
        let tried = saves.clone();
        let store = SettingsStore::new(
            move || Settings {
                recent_files: recent.clone(),
                ..Settings::default()
            },
            move |_| {
                tried.fetch_add(1, Ordering::SeqCst);
                Err(io::Error::other("locked"))
            },
        );
        (store, saves)
    }

    #[test]
    fn an_existing_recent_file_is_answered_without_saving() {
        let dir = tempdir().unwrap();
        let here = dir.path().join("here.md");
        fs::write(&here, "# here").unwrap();
        let here = here.to_string_lossy().into_owned();
        let (store, saves) = locked_store(vec![here.clone()]);
        let state = AppState::new(store);
        assert!(state.check_recent(&here));
        assert_eq!(saves.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_missing_recent_file_is_reported_even_when_the_save_fails() {
        let dir = tempdir().unwrap();
        let gone = dir.path().join("gone.md").to_string_lossy().into_owned();
        let (store, saves) = locked_store(vec![gone.clone()]);
        let state = AppState::new(store);
        assert!(!state.check_recent(&gone));
        assert_eq!(saves.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_missing_recent_file_leaves_the_list() {
        let dir = tempdir().unwrap();
        let here = dir.path().join("here.md");
        fs::write(&here, "# here").unwrap();
        let here = here.to_string_lossy().into_owned();
        let gone = dir.path().join("gone.md").to_string_lossy().into_owned();
        let (store, kept) = memory_store();
        let state = AppState::new(store);
        kept.lock().unwrap().recent_files = vec![gone.clone(), here.clone()];
        assert!(state.check_recent(&here));
        assert!(!state.check_recent(&gone));
        assert_eq!(kept.lock().unwrap().recent_files, [here]);
    }

    #[test]
    fn only_paths_in_the_recent_list_are_checked() {
        let dir = tempdir().unwrap();
        let other = dir.path().join("other.md");
        fs::write(&other, "# other").unwrap();
        let (store, saves) = locked_store(vec![]);
        let state = AppState::new(store);
        assert!(!state.check_recent(&other.to_string_lossy()));
        assert_eq!(saves.load(Ordering::SeqCst), 0);
    }

    struct Exported {
        /// The folder and name the dialog was given.
        offered: Option<(PathBuf, String)>,
        written: Vec<PathBuf>,
        outcome: Result<Option<String>, AppError>,
    }

    /// Runs an export of `tab` whose dialog answers `answer`.
    fn export_tab(
        state: &AppState,
        tab: &TabKey,
        answer: Option<&str>,
        meanwhile: impl FnOnce(),
    ) -> Exported {
        let (mut offered, mut written) = (None, Vec::new());
        let outcome = tauri::async_runtime::block_on(state.export(
            tab,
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

    fn export(state: &AppState, answer: Option<&str>, meanwhile: impl FnOnce()) -> Exported {
        export_tab(state, &tab(T1), answer, meanwhile)
    }

    #[test]
    fn export_offers_the_documents_name_and_writes_the_chosen_file() {
        let state = state();
        open(&state, &tab(T1), "D:/我的 文件/a.b.md", vec![]);
        let done = export(&state, Some("D:/out/c.pdf"), || {});
        assert_eq!(
            done.offered,
            Some((PathBuf::from("D:/我的 文件"), "a.b.pdf".into()))
        );
        assert_eq!(done.written, [PathBuf::from("D:/out/c.pdf")]);
        assert_eq!(done.outcome, Ok(Some("D:/out/c.pdf".into())));
        assert!(state.linked(&tab(T1), Path::new("D:/out/c.pdf")));
    }

    #[test]
    fn export_is_of_the_tab_asked_about() {
        let state = state();
        open(&state, &tab(T1), "D:/d/a.md", vec![]);
        open(&state, &tab(T2), "D:/d/b.md", vec![]);
        // Tab 1 changing or closing behind the dialog is no concern of tab 2's.
        let done = export_tab(&state, &tab(T2), Some("D:/out/b.pdf"), || {
            open(&state, &tab(T1), "D:/d/c.md", vec![]);
            state.close_tab(&tab(T1));
        });
        assert_eq!(done.offered, Some((PathBuf::from("D:/d"), "b.pdf".into())));
        assert_eq!(done.written, [PathBuf::from("D:/out/b.pdf")]);
        assert!(state.linked(&tab(T2), Path::new("D:/out/b.pdf")));
        assert!(!state.linked(&tab(T1), Path::new("D:/out/b.pdf")));

        // Its own document changing does stop it.
        let done = export_tab(&state, &tab(T2), Some("D:/out/b.pdf"), || {
            open(&state, &tab(T2), "D:/d/d.md", vec![]);
        });
        assert!(done.written.is_empty());
        assert!(done.outcome.is_err());

        // A tab with nothing open exports nothing.
        let done = export_tab(&state, &tab(3), Some("D:/out/x.pdf"), || {});
        assert_eq!((done.offered, done.written.len()), (None, 0));
    }

    #[test]
    fn a_cancelled_export_writes_nothing() {
        let state = state();
        open(&state, &tab(T1), "D:/d/a.md", vec![]);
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

        open(&state, &tab(T1), "D:/d/a.md", vec![]);
        let done = export(&state, Some("D:/d/x.txt"), || {});
        assert!(done.written.is_empty() && done.outcome.is_err());

        let done = export(&state, Some("D:/d/x.pdf"), || {
            open(&state, &tab(T1), "D:/d/b.md", vec![]);
        });
        assert!(done.written.is_empty());
        assert_eq!(done.outcome, Err(AppError::ExportOutdated));

        let done = export(&state, Some("D:/d/x.pdf"), || state.close_tab(&tab(T1)));
        assert!(done.written.is_empty() && done.outcome.is_err());
    }

    fn results(
        state: &AppState,
        tab: &TabKey,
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
        state.dispatch(tab, version, jobs, env, move |ready| {
            let _ = tx.send(ready);
        });
        (rx, dir)
    }

    #[test]
    fn dispatch_reports_each_job_with_its_tab() {
        let state = state();
        let jobs = vec![
            job("dg-0", DiagramKind::Pikchr, r#"box "A""#),
            job("dg-1", DiagramKind::Tikz, "x"),
        ];
        let version = open(&state, &tab(T2), "a.md", jobs.clone());
        let (rx, _dir) = results(&state, &tab(T2), version, jobs);
        let mut ready: Vec<DiagramReady> = rx.iter().collect();
        ready.sort_by(|a, b| a.id.cmp(&b.id));
        assert_eq!(ready.len(), 2);
        assert!(ready[0].svg.as_ref().unwrap().starts_with("<svg"));
        assert_eq!(ready[0].error, None);
        assert_eq!(
            serde_json::to_string(&ready[1]).unwrap(),
            r#"{"tab":2,"version":1,"id":"dg-1","svg":null,"error":{"type":"consentRequired"}}"#
        );
    }

    #[test]
    fn dispatch_drops_jobs_of_an_older_version_or_a_closed_tab() {
        let state = state();
        let jobs = vec![job("dg-0", DiagramKind::Pikchr, "box")];
        let old = open(&state, &tab(T1), "a.md", jobs.clone());
        open(&state, &tab(T1), "a.md", jobs.clone());
        let (rx, _dir) = results(&state, &tab(T1), old, jobs.clone());
        assert!(rx.iter().next().is_none());

        let v = open(&state, &tab(T2), "a.md", jobs.clone());
        state.close_tab(&tab(T2));
        let (rx, _dir) = results(&state, &tab(T2), v, jobs);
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
