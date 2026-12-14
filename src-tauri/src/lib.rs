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

use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

use commands::{AppState, SettingsStore};

// Learn more about Tauri commands at https://tauri.app/develop/calling-rust/
#[tauri::command]
fn greet(name: &str) -> String {
    format!("Hello, {}! You've been greeted from Rust!", name)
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
            greet,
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
