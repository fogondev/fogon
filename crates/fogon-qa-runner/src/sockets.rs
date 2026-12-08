//! The per-run directory of a Unix socket under `~/.fogon/run/qa-sockets` (FOGO-140, ADR 0016).
//!
//! QA's sandbox may write only there, so everything in the directory is input the runner does not
//! trust: the root is checked before use, and nothing is ever followed through a symlink.

use std::fmt::Write as _;
use std::fs::{self, DirBuilder};
use std::io::Read as _;
use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _};
use std::path::{Path, PathBuf};

use crate::sweep::write_owner;

/// The socket's file name inside its directory.
const SOCKET_NAME: &str = "multica.sock";

/// `<root>/<16 hex>/`, mode 0700, with the runner's owner record. Removed when dropped.
#[derive(Debug)]
pub(crate) struct SocketDir {
    path: PathBuf,
}

/// Sixteen lowercase hex digits from the system's random source.
fn random_name() -> Result<String, String> {
    let mut bytes = [0_u8; 8];
    fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut bytes))
        .map_err(|e| format!("random name: {}", e.kind()))?;
    let mut name = String::with_capacity(16);
    for byte in bytes {
        let _ = write!(name, "{byte:02x}");
    }
    Ok(name)
}

/// Whether `name` is a name the runner gives: exactly 16 lowercase hex digits.
pub(crate) fn is_run_name(name: &str) -> bool {
    name.len() == 16
        && name
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The root must be a real directory of `uid`, closed to group and others. It is created (0700)
/// when missing, which only works outside a sandbox: `fogon install` normally makes it.
fn check_root(root: &Path, uid: u32) -> Result<(), String> {
    if !root.is_absolute() {
        return Err("the socket directory needs HOME to be set".to_owned());
    }
    let missing = || {
        format!(
            "{} cannot be used: run `fogon install` to create it",
            root.display()
        )
    };
    if fs::symlink_metadata(root).is_err() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(root)
            .map_err(|_| missing())?;
    }
    let meta = fs::symlink_metadata(root).map_err(|_| missing())?;
    if meta.is_dir() && meta.uid() == uid && meta.mode() & 0o777 == 0o700 {
        Ok(())
    } else {
        Err(format!(
            "{} must be a real directory of this user with mode 0700 (it has mode {:o})",
            root.display(),
            meta.mode() & 0o7777
        ))
    }
}

impl SocketDir {
    /// A new directory under `root`, which must belong to `uid`.
    ///
    /// # Errors
    /// A one-line reason.
    pub(crate) fn create(root: &Path, uid: u32) -> Result<Self, String> {
        check_root(root, uid)?;
        for _ in 0..4 {
            let path = root.join(random_name()?);
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {
                    let dir = Self { path };
                    write_owner(&dir.path).map_err(|e| format!("owner record: {}", e.kind()))?;
                    return Ok(dir);
                }
                // A name that exists is never reused: take another.
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("socket directory: {}", e.kind())),
            }
        }
        Err("socket directory: no free name".to_owned())
    }

    /// Where the emulator's socket goes.
    pub(crate) fn socket(&self) -> PathBuf {
        self.path.join(SOCKET_NAME)
    }
}

impl Drop for SocketDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)] // test code may panic
mod tests {
    use std::os::unix::fs::{PermissionsExt as _, symlink};

    use super::*;

    fn uid(dir: &Path) -> u32 {
        fs::metadata(dir).unwrap().uid()
    }

    fn private(dir: &Path) {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn a_directory_is_private_named_in_hex_and_removed_when_dropped() {
        let tmp = tempfile::tempdir().unwrap();
        private(tmp.path());
        let dir = SocketDir::create(tmp.path(), uid(tmp.path())).unwrap();
        let name = dir.path.file_name().unwrap().to_str().unwrap().to_owned();
        assert!(is_run_name(&name), "{name}");
        assert_eq!(
            fs::metadata(&dir.path).unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(dir.socket(), dir.path.join("multica.sock"));
        let path = dir.path.clone();
        drop(dir);
        assert!(!path.exists());
    }

    #[test]
    fn a_missing_root_is_created_private() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("qa-sockets");
        SocketDir::create(&root, uid(tmp.path())).unwrap();
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn a_root_that_is_a_symlink_open_or_someone_elses_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        DirBuilder::new().mode(0o700).create(&real).unwrap();
        let link = tmp.path().join("link");
        symlink(&real, &link).unwrap();
        assert!(SocketDir::create(&link, uid(&real)).is_err());
        let open = tmp.path().join("open");
        DirBuilder::new().mode(0o755).create(&open).unwrap();
        fs::set_permissions(&open, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(SocketDir::create(&open, uid(&open)).is_err());
        assert!(SocketDir::create(&real, uid(&real).wrapping_add(1)).is_err());
        assert_eq!(fs::read_dir(&real).unwrap().count(), 0, "nothing was made");
    }

    #[test]
    fn only_sixteen_lowercase_hex_digits_are_a_run_name() {
        assert!(is_run_name("0123456789abcdef"));
        for bad in [
            "",
            "0123456789ABCDEF",
            "0123456789abcde",
            "0123456789abcdeg",
            "../0123456789abc",
        ] {
            assert!(!is_run_name(bad), "{bad}");
        }
    }
}
