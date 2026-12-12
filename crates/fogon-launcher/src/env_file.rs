//! The per-run env file of the `sbx` launcher and of `fogon sandbox exec` (FOGO-192): the run's environment travels to
//! `sbx exec` in a private file, never on its command line. Errors name paths, never content.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Files older than this are leftovers of a launch that was killed without cleaning up.
pub const STALE_AFTER: Duration = Duration::from_secs(3600);

/// The run's environment as the lines of an env file: the verbatim lines of `sandbox.env`, then
/// `NAME=value` pairs. Values never reach a `Debug` print or an error.
#[derive(Clone, PartialEq, Eq)]
pub struct RunEnv {
    lines: Vec<String>,
}

impl RunEnv {
    /// An env file made of these lines (see [`merge_env_lines`]).
    #[must_use]
    pub fn from_lines(lines: Vec<String>) -> Self {
        Self { lines }
    }

    /// The file's text, one `NAME=value` per line.
    #[must_use]
    pub fn render(&self) -> String {
        let mut text = self.lines.join("\n");
        text.push('\n');
        text
    }

    /// The variable names, without values; comments and blank lines are skipped.
    #[must_use]
    pub fn names(&self) -> Vec<&str> {
        self.lines
            .iter()
            .filter_map(|line| line_name(line))
            .collect()
    }
}

impl std::fmt::Debug for RunEnv {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunEnv")
            .field("names", &self.names())
            .finish()
    }
}

/// The name of an env-file line: the text before the first `=`, none for blanks and comments.
fn line_name(line: &str) -> Option<&str> {
    let name = line.split('=').next().unwrap_or_default().trim();
    (!name.is_empty() && !name.starts_with('#')).then_some(name)
}

/// Why an env file cannot be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvError(pub String);

impl std::fmt::Display for EnvError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for EnvError {}

/// The lines of an env file: the verbatim lines of `sandbox.env` that no pair shadows, then
/// `NAME=value` for every pair.
///
/// # Errors
/// [`EnvError`] when a value has a line break, which an env file cannot carry.
pub fn merge_env_lines(
    sandbox_env: Option<&str>,
    pairs: &[(String, String)],
) -> Result<Vec<String>, EnvError> {
    let mut lines: Vec<String> = Vec::new();
    for line in sandbox_env.unwrap_or_default().lines() {
        let shadowed = line_name(line).is_some_and(|n| pairs.iter().any(|(own, _)| own == n));
        if !shadowed {
            lines.push(line.to_owned());
        }
    }
    for (name, value) in pairs {
        if value.contains(['\n', '\r', '\0']) {
            return Err(EnvError(format!(
                "the value of {name} has a line break; an env file cannot carry it"
            )));
        }
        lines.push(format!("{name}={value}"));
    }
    Ok(lines)
}

/// Where the run's env files go: `<home>/.fogon/run/exec-env`.
#[must_use]
pub fn dir_of(home: &Path) -> PathBuf {
    home.join(".fogon").join("run").join("exec-env")
}

/// Creates `dir` (mode 0700) when missing and checks it is a real directory of the same owner
/// as `home`, closed to group and others; a wider mode is narrowed once.
///
/// # Errors
/// A message naming the path when it cannot be made private.
pub fn prepare_dir(dir: &Path, home: &Path) -> Result<(), String> {
    if fs::symlink_metadata(dir).is_err() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let owner = fs::metadata(home)
        .map_err(|e| format!("{}: {e}", home.display()))?
        .uid();
    let check = || -> Result<bool, String> {
        let meta = fs::symlink_metadata(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        if !meta.is_dir() {
            return Err(format!("{} is not a real directory", dir.display()));
        }
        if meta.uid() != owner {
            return Err(format!("{} belongs to another user", dir.display()));
        }
        Ok(meta.permissions().mode().trailing_zeros() >= 6)
    };
    if !check()? {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700))
            .map_err(|e| format!("{}: {e}", dir.display()))?;
        if !check()? {
            return Err(format!("{} is open to other users", dir.display()));
        }
    }
    Ok(())
}

/// A written env file; dropping it removes the file.
#[derive(Debug)]
pub struct EnvFile {
    path: PathBuf,
}

impl Drop for EnvFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Writes `body` to `path` with mode 0600, created exclusively so a planted symlink is never
/// followed. An existing path is stale (the name has the shim's own pid): it is removed and
/// created once more.
///
/// # Errors
/// A message naming the path when the file cannot be written.
pub fn write(path: &Path, body: &str) -> Result<EnvFile, String> {
    let create = || {
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path)
    };
    let mut file = match create() {
        Ok(file) => file,
        Err(first) if first.kind() == std::io::ErrorKind::AlreadyExists => {
            fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
            create().map_err(|e| format!("{}: {e}", path.display()))?
        }
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let guard = EnvFile {
        path: path.to_owned(),
    };
    file.write_all(body.as_bytes())
        .map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(guard)
}

/// Removes `.env` files (and symlinks) of `dir` last modified more than `max_age` ago. Never
/// follows a symlink; errors are ignored.
pub fn sweep(dir: &Path, max_age: Duration) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().is_none_or(|ext| ext != "env") {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !(meta.is_file() || meta.is_symlink()) {
            continue;
        }
        let old = meta
            .modified()
            .ok()
            .and_then(|time| SystemTime::now().duration_since(time).ok())
            .is_some_and(|age| age > max_age);
        if old {
            let _ = fs::remove_file(&path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    fn mode(path: &Path) -> u32 {
        fs::symlink_metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_file_is_private_and_the_directory_closed() {
        let home = tempfile::tempdir().unwrap();
        let dir = dir_of(home.path());
        prepare_dir(&dir, home.path()).unwrap();
        assert_eq!(mode(&dir), 0o700);
        let path = dir.join("r-1.env");
        let guard = write(&path, "A=1\n").unwrap();
        assert_eq!(mode(&path), 0o600);
        assert_eq!(fs::read_to_string(&path).unwrap(), "A=1\n");
        drop(guard);
        assert!(!path.exists());
    }

    #[test]
    fn a_wide_directory_is_narrowed_and_a_symlink_refused() {
        let home = tempfile::tempdir().unwrap();
        let dir = home.path().join("d");
        fs::create_dir(&dir).unwrap();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        prepare_dir(&dir, home.path()).unwrap();
        assert_eq!(mode(&dir), 0o700);
        let link = home.path().join("l");
        symlink(&dir, &link).unwrap();
        let error = prepare_dir(&link, home.path()).unwrap_err();
        assert!(error.contains("not a real directory"), "{error}");
    }

    #[test]
    fn a_planted_symlink_is_replaced_and_its_target_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("target");
        fs::write(&target, "keep").unwrap();
        let path = tmp.path().join("r-1.env");
        symlink(&target, &path).unwrap();
        let guard = write(&path, "SECRET=x\n").unwrap();
        assert_eq!(fs::read_to_string(&target).unwrap(), "keep");
        assert!(!fs::symlink_metadata(&path).unwrap().is_symlink());
        assert_eq!(mode(&path), 0o600);
        drop(guard);
    }

    #[test]
    fn two_runs_keep_their_own_files() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("t-1.env"), tmp.path().join("t-2.env"));
        let first = write(&a, "A=1\n").unwrap();
        let second = write(&b, "B=2\n").unwrap();
        drop(first);
        assert!(!a.exists());
        assert!(b.exists());
        drop(second);
    }

    #[test]
    fn the_sweep_removes_old_env_files_only() {
        let tmp = tempfile::tempdir().unwrap();
        let (old, fresh, other) = (
            tmp.path().join("old.env"),
            tmp.path().join("fresh.env"),
            tmp.path().join("old.txt"),
        );
        for path in [&old, &fresh, &other] {
            fs::write(path, "x").unwrap();
        }
        let two_hours = SystemTime::now() - Duration::from_secs(7200);
        for path in [&old, &other] {
            fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(two_hours)
                .unwrap();
        }
        sweep(tmp.path(), STALE_AFTER);
        assert!(!old.exists());
        assert!(fresh.exists());
        assert!(other.exists());
    }

    #[test]
    fn an_own_pair_shadows_the_same_name_in_the_sandbox_file() {
        let pairs = vec![("A".to_owned(), "2".to_owned())];
        let lines = merge_env_lines(Some("# c\nA=1\nB=3\n"), &pairs).unwrap();
        assert_eq!(lines, ["# c", "B=3", "A=2"]);
        let env = RunEnv::from_lines(lines);
        assert_eq!(env.names(), ["B", "A"]);
        assert_eq!(env.render(), "# c\nB=3\nA=2\n");
        assert!(!format!("{env:?}").contains('3'), "names only");
    }

    #[test]
    fn a_value_with_a_line_break_is_refused() {
        let pairs = vec![("X".to_owned(), "a\nsecret".to_owned())];
        let error = merge_env_lines(None, &pairs).unwrap_err();
        assert!(error.0.contains("the value of X"), "{error}");
        assert!(!error.0.contains("secret"), "{error}");
    }
}
