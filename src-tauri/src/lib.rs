pub mod commands;
pub mod diagrams;
pub mod document;
pub mod error;
pub mod files;
pub mod image_header;
pub mod images;
pub mod limits;
pub mod nesting;
pub mod pdf;
pub mod render;
pub mod sanitize;
pub mod serialize;
pub mod settings;
pub mod watch;

use std::path::Path;

use tauri::plugin::TauriPlugin;
use tauri::{AppHandle, Emitter, Manager, Url, WindowEvent, Wry};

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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let state = AppState::new(SettingsStore::new(settings::load, settings::save));
    if let Some(path) = std::env::args_os()
        .nth(1)
        .and_then(|arg| absolute_from(Path::new(""), &arg.to_string_lossy()))
    {
        state.queue_paths(MAIN, vec![path]);
    }

    tauri::Builder::default()
        // Must be the first plugin.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            open_in_tab(app, args.get(1), &cwd)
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
                window.state::<AppState>().remove_window(window.label());
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::open_file,
            commands::open_document,
            commands::allow_tikz,
            commands::allow_image,
            commands::draw_large_diagram,
            commands::resolve_link,
            commands::get_settings,
            commands::update_ui_settings,
            commands::open_settings_file,
            commands::check_recent,
            commands::clear_recent,
            commands::take_open_paths,
            commands::close_tab,
            commands::reset_tabs,
            commands::export_pdf,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

/// `arg`, a path on a command line run in `cwd`, as an absolute path.
fn absolute_from(cwd: &Path, arg: &str) -> Option<String> {
    let path = std::path::absolute(cwd.join(arg)).ok()?;
    Some(path.to_string_lossy().into_owned())
}

/// The one window; its page holds the tabs.
const MAIN: &str = "main";

/// A second launch of the application: its file becomes a tab of the running
/// window, which comes to the front.
fn open_in_tab(app: &AppHandle, arg: Option<&String>, cwd: &str) {
    let Some(window) = app
        .get_webview_window(MAIN)
        .or_else(|| app.webview_windows().into_values().next())
    else {
        return;
    };
    if let Some(path) = arg.and_then(|arg| absolute_from(Path::new(cwd), arg)) {
        app.state::<AppState>()
            .queue_paths(window.label(), vec![path]);
        // The page takes the queued paths; one that is not listening yet takes
        // them when it starts.
        let _ = window.emit_to(window.label(), "open-requested", ());
    }
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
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
        for url in [
            "tauri://localhost/",
            "http://tauri.localhost/index.html",
            "https://tauri.localhost/#a",
        ] {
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
}
