//! Finding the provider CLI in a search path.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// The first executable regular file (or symlink to one) named `name` in an absolute entry of
/// `search_path`. Empty and relative entries are skipped, so a `claude` planted in the current
/// directory is never run.
pub(crate) fn find(name: &str, search_path: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(search_path)
        .filter(|entry| entry.is_absolute())
        .map(|entry| entry.join(name))
        .find(|candidate| is_executable(candidate))
}

fn is_executable(path: &Path) -> bool {
    let Ok(metadata) = std::fs::metadata(path) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.is_file() && metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // test code may panic

    use std::os::unix::fs::PermissionsExt;

    use super::find;

    fn tool(dir: &std::path::Path, mode: u32) {
        let path = dir.join("claude");
        std::fs::write(&path, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn finds_the_first_executable_in_order() {
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        tool(a.path(), 0o644);
        tool(b.path(), 0o755);
        let path = std::env::join_paths([a.path(), b.path()]).unwrap();
        assert_eq!(find("claude", &path), Some(b.path().join("claude")));
        assert_eq!(find("codex", &path), None);
    }

    #[test]
    fn follows_a_symlink_to_an_executable() {
        let (real, links) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        tool(real.path(), 0o755);
        std::os::unix::fs::symlink(real.path().join("claude"), links.path().join("claude"))
            .unwrap();
        assert_eq!(
            find("claude", links.path().as_os_str()),
            Some(links.path().join("claude"))
        );
    }

    #[test]
    fn skips_empty_and_relative_entries() {
        let dir = tempfile::tempdir().unwrap();
        tool(dir.path(), 0o755);
        // A relative way to the same directory, from wherever the test runs (`..` stops at `/`).
        let absolute = dir.path().to_string_lossy().into_owned();
        let relative = format!("{}{}", "../".repeat(64), absolute.trim_start_matches('/'));
        assert!(std::path::Path::new(&relative).join("claude").is_file());
        // `.` and the empty entry mean the current directory.
        let only_relative = std::ffi::OsString::from(format!("{relative}:.:"));
        assert_eq!(find("claude", &only_relative), None);
        let with_absolute = std::ffi::OsString::from(format!("{relative}::{absolute}"));
        assert_eq!(
            find("claude", &with_absolute),
            Some(dir.path().join("claude"))
        );
    }
}
