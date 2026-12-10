//! The folder picker (D96): the system's own directory dialog, as a command of the app instead of a plugin.
//!
//! The command takes no argument and returns only the path the human chose: it reads nothing from the folder, so the
//! webview gets no file access from it (the desktop gate bans the fs plugin).

use rfd::AsyncFileDialog;

/// The absolute path of the folder in the chosen answer, as text; `None` when the picker was cancelled or the path is
/// not valid UTF-8 (the daemon only takes text paths).
pub fn folder_text(chosen: Option<std::path::PathBuf>) -> Option<String> {
    chosen.and_then(|path| path.into_os_string().into_string().ok())
}

/// Tauri command: opens the native folder picker. `rfd`'s async dialog runs on the platform's UI thread itself (the
/// main thread on macOS), so it is safe to await from here.
#[tauri::command]
pub async fn pick_folder() -> Option<String> {
    let handle = AsyncFileDialog::new().pick_folder().await;
    folder_text(handle.map(|folder| folder.path().to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::folder_text;
    use std::path::PathBuf;

    #[test]
    fn a_cancelled_picker_gives_nothing() {
        assert_eq!(folder_text(None), None);
    }

    #[test]
    fn a_chosen_folder_gives_its_path_as_text() {
        assert_eq!(
            folder_text(Some(PathBuf::from("/Users/me/alpha"))),
            Some("/Users/me/alpha".to_owned())
        );
    }
}
