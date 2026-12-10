//! Fogón desktop app, the Tauri side. Desktop concerns only (D47): one window, two custom commands, the navigation
//! guard and the plugins the capability list names. The webview talks to `fogond` itself.

mod connection;
mod navigation;
mod start;

use tauri::{WebviewUrl, WebviewWindowBuilder, webview::NewWindowResponse};

/// Starts the app.
///
/// # Panics
/// When Tauri cannot start (no webview, a broken configuration).
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![
            connection::fogond_connection,
            start::fogond_start
        ])
        .setup(|app| {
            WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                .title("Fogón")
                .inner_size(1280.0, 800.0)
                .min_inner_size(960.0, 640.0)
                .on_navigation(|url| navigation::is_allowed_navigation(url, cfg!(debug_assertions)))
                .on_new_window(|_url, _features| NewWindowResponse::Deny)
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("error while running the Fogón desktop app");
}
