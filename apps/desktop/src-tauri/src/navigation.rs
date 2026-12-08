//! The navigation guard: the webview may only ever show the app's own origin.

use tauri::Url;

/// The dev server origin, allowed in debug builds only.
const DEV_ORIGIN: (&str, &str, u16) = ("http", "localhost", 1420);

/// Whether the webview may navigate to `url`.
///
/// Allowed: `tauri://localhost`, `http(s)://tauri.localhost` and, in debug builds only, `http://localhost:1420`.
/// Everything else (other hosts, `file:`, `javascript:`, `data:`, `blob:`) is refused; links go through the opener.
#[must_use]
pub fn is_allowed_navigation(url: &Url, debug: bool) -> bool {
    match (url.scheme(), url.host_str()) {
        ("tauri", Some("localhost")) => url.port().is_none(),
        ("http" | "https", Some("tauri.localhost")) => url.port().is_none(),
        (scheme, Some(host)) if debug => {
            url.port() == Some(DEV_ORIGIN.2) && scheme == DEV_ORIGIN.0 && host == DEV_ORIGIN.1
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn allowed(url: &str, debug: bool) -> bool {
        is_allowed_navigation(&Url::parse(url).expect("test url"), debug)
    }

    #[test]
    fn allows_the_app_origins() {
        for url in [
            "tauri://localhost/",
            "tauri://localhost/chat/fogon",
            "http://tauri.localhost/",
            "https://tauri.localhost/service",
        ] {
            assert!(allowed(url, false), "{url}");
        }
    }

    #[test]
    fn refuses_everything_else() {
        for url in [
            "https://example.com/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<p>x</p>",
            "blob:https://tauri.localhost/1",
            "http://tauri.localhost.evil.com/",
            "tauri://evil/",
            "tauri://localhost:9999/",
            "http://127.0.0.1:1420/",
        ] {
            assert!(!allowed(url, false), "{url}");
            assert!(!allowed(url, true), "{url}");
        }
    }

    #[test]
    fn the_dev_server_is_allowed_in_debug_builds_only() {
        assert!(allowed("http://localhost:1420/", true));
        assert!(!allowed("http://localhost:1420/", false));
        assert!(!allowed("http://localhost:3000/", true));
        assert!(!allowed("https://localhost:1420/", true));
    }
}
