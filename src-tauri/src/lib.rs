pub mod commands;
pub mod diagrams;
pub mod document;
pub mod images;
pub mod render;
pub mod sanitize;
pub mod settings;
pub mod watch;

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, WindowEvent, Wry};

use commands::{AppState, SettingsStore};

/// Whether `url` is the application's own page. `dev` is the development server.
fn is_app_url(url: &Url, dev: Option<&Url>) -> bool {
    matches!(
        (url.scheme(), url.host_str()),
        ("tauri", Some("localhost")) | ("http" | "https", Some("tauri.localhost"))
    ) || dev.is_some_and(|dev| dev.origin() == url.origin())
}

/// Keeps every window on the application, whatever a document or a drawing in
/// it tries. A plugin, so that it covers the windows made from the config too.
fn navigation_guard() -> TauriPlugin<Wry> {
    tauri::plugin::Builder::new("navigation-guard")
        .on_navigation(|webview, url| {
            let dev = webview.config().build.dev_url.as_ref();
            is_app_url(url, dev.filter(|_| tauri::is_dev()))
        })
        .build()
}

/// Extensions that run something when a file is opened.
const EXECUTABLE: &str =
    "exe bat cmd com ps1 psm1 vbs vbe js jse wsf wsh msi msp lnk scr hta cpl reg jar appx msix";

fn is_executable(path: &Path) -> bool {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    // Windows drops trailing dots and spaces from a name.
    let name = name.trim_end_matches(['.', ' ']);
    // A `:` names an alternate data stream, which hides the real extension.
    name.contains(':')
        || name.rsplit_once('.').is_some_and(|(_, ext)| {
            EXECUTABLE
                .split(' ')
                .any(|known| known.eq_ignore_ascii_case(ext))
        })
}

/// Opens a file a document links to with its program. Here rather than through
/// the opener's permission, which would let the page open any path at all.
#[tauri::command]
fn open_file(path: String) -> Result<(), String> {
    let file = Path::new(&path);
    if is_executable(file) {
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        return Err(format!("不開啟可執行檔：{name}"));
    }
    tauri_plugin_opener::open_path(file, None::<&str>).map_err(|e| format!("無法開啟檔案：{e}"))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = AppState::new(SettingsStore::new(settings::load, settings::save));
    if let Some(path) = std::env::args_os()
        .nth(1)
        .and_then(|arg| absolute_from(Path::new(""), &arg.to_string_lossy()))
    {
        state.set_initial_path("main", path);
    }

    tauri::Builder::default()
        // Must be the first plugin.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            open_window(app, args.get(1), &cwd)
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(navigation_guard())
        .manage(state)
        .register_asynchronous_uri_scheme_protocol("mdimg", |context, request, responder| {
            let state = context.app_handle().state::<AppState>();
            let path = state.image(context.webview_label(), request.uri().path());
            std::thread::spawn(move || responder.respond(images::respond(path)));
        })
        .on_window_event(|window, event| {
            if let WindowEvent::Destroyed = event {
                window.state::<AppState>().remove(window.label());
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_file,
            commands::open_document,
            commands::allow_tikz,
            commands::resolve_link,
            commands::get_settings,
            commands::update_ui_settings,
            commands::open_settings_file,
            commands::initial_path,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// `arg`, a path on a command line run in `cwd`, as an absolute path.
fn absolute_from(cwd: &Path, arg: &str) -> Option<String> {
    let path = std::path::absolute(cwd.join(arg)).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// The window for a second launch of the application.
fn open_window(app: &AppHandle, arg: Option<&String>, cwd: &str) {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let label = format!("doc-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    if let Some(path) = arg.and_then(|arg| absolute_from(Path::new(cwd), arg)) {
        app.state::<AppState>().set_initial_path(&label, path);
    }
    let app = app.clone();
    // Building a window inside an event handler deadlocks on Windows.
    std::thread::spawn(move || {
        let built = WebviewWindowBuilder::new(&app, &label, WebviewUrl::default())
            .title("md-viewer")
            .inner_size(1100.0, 800.0)
            .build();
        if let Err(e) = built {
            eprintln!("cannot open a window: {e}");
            app.state::<AppState>().remove(&label);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(url: &str, dev: Option<&str>) -> bool {
        let dev = dev.map(|d| Url::parse(d).unwrap());
        is_app_url(&Url::parse(url).unwrap(), dev.as_ref())
    }

    #[test]
    fn the_window_stays_on_the_application() {
        for url in ["tauri://localhost/", "http://tauri.localhost/index.html", "https://tauri.localhost/#a"] {
            assert!(allowed(url, None), "{url}");
        }
        for url in [
            "https://example.com/",
            "http://tauri.localhost.example.com/",
            "http://localhost:1420/",
            "http://mdimg.localhost/1/0",
            "file:///C:/a.html",
            "data:text/html,x",
            "about:blank",
        ] {
            assert!(!allowed(url, None), "{url}");
        }
    }

    #[test]
    fn the_dev_server_is_the_application_while_developing() {
        let dev = Some("http://localhost:1420");
        assert!(allowed("http://localhost:1420/index.html", dev));
        assert!(!allowed("http://localhost:1421/", dev));
        assert!(!allowed("http://example.com:1420/", dev));
        assert!(!allowed("https://localhost:1420/", dev));
    }

    #[test]
    fn executables_are_not_opened() {
        let listed = "exe bat cmd com ps1 psm1 vbs vbe js jse wsf wsh msi msp lnk scr hta cpl reg jar appx msix";
        for ext in listed.split(' ') {
            assert!(is_executable(Path::new(&format!("a.{ext}"))), "{ext}");
            assert!(is_executable(Path::new(&format!("A.{}", ext.to_uppercase()))), "{ext}");
        }
        for path in ["a.exe.", "a.exe ", "a.exe. .", "a.exe::$DATA", "a.txt:b.exe", ".bat"] {
            assert!(is_executable(Path::new(path)), "{path}");
        }
        for path in ["a.txt", "a.png", "exe", "x.exe/readme", "a.json"] {
            assert!(!is_executable(Path::new(path)), "{path}");
        }
    }

    #[test]
    fn open_file_refuses_an_executable_before_touching_it() {
        assert_eq!(open_file("gone/run.BAT".into()), Err("不開啟可執行檔：run.BAT".into()));
    }
}
