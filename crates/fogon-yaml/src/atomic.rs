//! The one way `fogon` replaces a configuration file: the previous text is kept as
//! `<name>.<RFC3339>.bak` (mode `0600`), the new text goes to a temporary file next to it and is
//! renamed over it. `fogond` (`factory.yaml`) and the opened-folders list share it.
//!
//! Nothing here carries the content of a file in an error.

use std::fs::{self, OpenOptions};
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use fogon_core::shared::domain::format_rfc3339;

use crate::MAX_FILE_BYTES;

/// Why a file could not be read or replaced.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Failure {
    /// The file cannot be read, is not a regular file, is too large or is not UTF-8.
    Unreadable,
    /// A write failed. The file is as it was.
    Write,
}

/// The text of a regular file of at most [`MAX_FILE_BYTES`] that is valid UTF-8, with its
/// permissions. A link is not followed.
///
/// # Errors
/// [`Failure::Unreadable`].
pub fn read_text(path: &Path) -> Result<(String, fs::Permissions), Failure> {
    let meta = fs::symlink_metadata(path).map_err(|_| Failure::Unreadable)?;
    if !meta.is_file() {
        return Err(Failure::Unreadable);
    }
    let mut bytes = Vec::new();
    fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|_| Failure::Unreadable)?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(Failure::Unreadable);
    }
    let text = String::from_utf8(bytes).map_err(|_| Failure::Unreadable)?;
    Ok((text, meta.permissions()))
}

/// The text of the file at `path`, only if the open descriptor is the file `before` described
/// (same device and inode), a regular file, and at most `max` bytes. At most `max + 1` bytes are
/// read, so a file that grows cannot overrun the read.
#[must_use]
pub fn read_checked(path: &Path, before: &fs::Metadata, max: u64) -> Option<String> {
    if !before.file_type().is_file() {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let now = file.metadata().ok()?;
    #[cfg(unix)]
    if (now.dev(), now.ino()) != (before.dev(), before.ino()) {
        return None;
    }
    if !now.file_type().is_file() || now.len() > max {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(max + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > max {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// A new private file next to `path` that nothing else has: `<name>.<RFC3339>.bak`, then `.1`,
/// `.2`, ... It holds `text`, the file's text before the change.
///
/// # Errors
/// [`Failure::Write`].
pub fn backup(path: &Path, text: &str, now_ms: i64) -> Result<PathBuf, Failure> {
    let stamp = format_rfc3339(now_ms).ok_or(Failure::Write)?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(Failure::Write)?;
    for attempt in 0..100 {
        let suffix = if attempt == 0 {
            String::new()
        } else {
            format!(".{attempt}")
        };
        let target = path.with_file_name(format!("{name}.{stamp}.bak{suffix}"));
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(&target) {
            Ok(mut file) => {
                file.write_all(text.as_bytes())
                    .and_then(|()| file.sync_all())
                    .map_err(|_| Failure::Write)?;
                return Ok(target);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return Err(Failure::Write),
        }
    }
    Err(Failure::Write)
}

/// Counts the writes of this process, to give each its own temporary file.
static WRITES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Writes `text` to a temporary file next to `path` (private while it is written, then with
/// `permissions` when given) and renames it over `path`.
///
/// # Errors
/// [`Failure::Write`]; the temporary file is removed.
pub fn replace(
    path: &Path,
    text: &str,
    permissions: Option<&fs::Permissions>,
) -> Result<(), Failure> {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or(Failure::Write)?;
    // One temporary file per write: two writes never share it, and a leftover of a crash is not
    // reused (`create_new` below).
    let unique = WRITES.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let temp = path.with_file_name(format!(".{name}.{}.{unique}.tmp", std::process::id()));
    let write = || -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        #[cfg(unix)]
        if let Some(permissions) = permissions {
            fs::set_permissions(
                &temp,
                fs::Permissions::from_mode(permissions.mode() & 0o777),
            )?;
        }
        #[cfg(not(unix))]
        let _ = permissions;
        fs::rename(&temp, path)
    };
    write().map_err(|_| {
        let _ = fs::remove_file(&temp);
        Failure::Write
    })
}
