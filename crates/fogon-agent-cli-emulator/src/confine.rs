//! File flags are confined to the run root: the directory that holds the state file.
//!
//! The caller may be a model with a shell, so `--content-file /etc/passwd` or a symlink in `run/`
//! must not make the stand-in read (and record) a file of the host.

use std::path::{Path, PathBuf};

use crate::{Fail, failed};

/// Accepted until the container (E2): the path is checked and then opened, so a symlink swapped
/// inside the run between the two could escape the check. The emulator is single-threaded and
/// the caller's shell cannot run between the two calls; the container removes the host files
/// from reach altogether, which is the real fix.
///
/// The canonical path of `name` (relative to `cwd`), refused unless it is inside `root`.
/// Symlinks are resolved before the check; nothing is read here.
pub(crate) fn confined(root: &Path, cwd: &Path, name: &str) -> Result<PathBuf, Fail> {
    let refused = || failed(format!("{name}: refused, the file is outside the run"));
    let root = root.canonicalize().map_err(|_| refused())?;
    let real = cwd.join(name).canonicalize().map_err(|_| refused())?;
    if real.starts_with(&root) {
        Ok(real)
    } else {
        Err(refused())
    }
}

/// Reads a text file confined to the run root.
pub(crate) fn read_confined(root: &Path, cwd: &Path, name: &str) -> Result<String, Fail> {
    let path = confined(root, cwd, name)?;
    std::fs::read_to_string(&path).map_err(|e| failed(format!("cannot read {name}: {e}")))
}
