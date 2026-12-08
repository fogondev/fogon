//! Online backups: consistent copies of `memory.db` while it is in use, keeping the last few.

use std::path::{Path, PathBuf};

use brasa_core::application::ports::StoreError;
use brasa_core::domain::Timestamp;

use crate::SqliteStore;
use crate::rows::db;

const PREFIX: &str = "memory-";
const SUFFIX: &str = ".db";

/// Create `dir` and its missing parents with mode `0700`.
pub(crate) fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Refuse a directory that others can read or enter: the backups would leak through it.
fn refuse_shared_dir(dir: &Path) -> Result<(), StoreError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(dir)
            .map_err(|e| io(dir, &e))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(StoreError(format!(
                "{} is open to other users (mode {:o}); use a private directory (0700)",
                dir.display(),
                mode & 0o777
            )));
        }
    }
    Ok(())
}

fn io(path: &Path, error: &std::io::Error) -> StoreError {
    StoreError(format!("{}: {error}", path.display()))
}

/// The backups in `dir`, oldest first. Names sort by time because the time is zero-padded.
fn backups(dir: &Path) -> Result<Vec<PathBuf>, StoreError> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| io(dir, &e))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with(PREFIX) && n.ends_with(SUFFIX))
        })
        .collect();
    found.sort();
    Ok(found)
}

impl SqliteStore {
    /// Write a consistent copy of the database to `dir` (created `0700` if missing; refused if
    /// others can read it) as
    /// `memory-<time>-<n>.db` with mode `0600`, then delete the oldest copies beyond `keep`.
    /// Returns the new copy's path.
    ///
    /// # Errors
    /// When the directory or the copy cannot be written.
    pub async fn backup(
        &self,
        dir: &Path,
        keep: usize,
        now: Timestamp,
    ) -> Result<PathBuf, StoreError> {
        create_private_dir(dir).map_err(|e| io(dir, &e))?;
        refuse_shared_dir(dir)?;
        // `memory-<time>-<n>.db`: zero-padded so names sort in time order, `n` for copies made
        // in the same second.
        let stamp = format!("{PREFIX}{:020}", now.unix().max(0));
        let mut n = 0_u32;
        let mut path = dir.join(format!("{stamp}-{n:03}{SUFFIX}"));
        while path.exists() {
            n += 1;
            path = dir.join(format!("{stamp}-{n:03}{SUFFIX}"));
        }
        let target = path
            .to_str()
            .ok_or_else(|| StoreError(format!("{} is not UTF-8", path.display())))?;
        // The copy is created empty with mode 0600 first, so it is never readable by others,
        // not even while SQLite writes it. VACUUM INTO accepts an empty file.
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&path).map_err(|e| io(&path, &e))?;
        sqlx::query("VACUUM INTO ?")
            .bind(target)
            .execute(self.pool())
            .await
            .map_err(|e| db(&e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
                .map_err(|e| io(&path, &e))?;
        }
        let all = backups(dir)?;
        let excess = all.len().saturating_sub(keep.max(1));
        for old in &all[..excess] {
            std::fs::remove_file(old).map_err(|e| io(old, &e))?;
        }
        Ok(path)
    }
}
