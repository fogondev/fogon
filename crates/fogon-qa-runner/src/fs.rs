use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use fogon_core::qa::application::{PathKind, QaFilesystem};

/// The real filesystem. Everything here is read-only.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdFilesystem;

impl QaFilesystem for StdFilesystem {
    fn working_dir(&self) -> Result<PathBuf, String> {
        let cwd =
            std::env::current_dir().map_err(|e| format!("working directory: {}", e.kind()))?;
        fs::canonicalize(cwd).map_err(|e| format!("working directory: {}", e.kind()))
    }

    fn canonicalize(&self, path: &Path) -> Result<PathBuf, String> {
        fs::canonicalize(path).map_err(|e| e.kind().to_string())
    }

    fn kind(&self, path: &Path) -> PathKind {
        match fs::symlink_metadata(path) {
            Err(_) => PathKind::Missing,
            Ok(m) if m.file_type().is_symlink() => PathKind::Symlink,
            Ok(m) if m.is_file() => PathKind::File,
            Ok(m) if m.is_dir() => PathKind::Dir,
            Ok(_) => PathKind::Other,
        }
    }

    fn read_scenario(&self, path: &Path, max_bytes: usize) -> Result<String, String> {
        // Open first, then compare the open file with what the path is now: a path swapped for
        // a symlink between the checks and the read is refused, never followed.
        let file = File::open(path).map_err(|e| e.kind().to_string())?;
        let opened = file.metadata().map_err(|e| e.kind().to_string())?;
        let named = fs::symlink_metadata(path).map_err(|e| e.kind().to_string())?;
        if !opened.is_file()
            || named.file_type().is_symlink()
            || (opened.dev(), opened.ino()) != (named.dev(), named.ino())
        {
            return Err("must be a regular file, not a symlink".to_owned());
        }
        let mut bytes = Vec::new();
        file.take(max_bytes as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| e.kind().to_string())?;
        if bytes.len() > max_bytes {
            return Err(format!("is larger than {} KiB", max_bytes / 1024));
        }
        String::from_utf8(bytes).map_err(|_| "is not valid UTF-8".to_owned())
    }
}
