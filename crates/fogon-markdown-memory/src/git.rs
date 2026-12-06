//! The git writer of the memory repo (ADR 0009): every write is one commit, made under an
//! exclusive lock, with hooks off and no shell. Parts C (propose) and D (decide) share it.

use std::fs::{self, File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use fogon_core::memory::application::MemoryError;

/// How long a write waits for the lock before giving up.
pub(crate) const LOCK_WAIT: Duration = Duration::from_secs(10);

/// One file change of a commit: `None` content deletes the file.
pub(crate) struct FileChange {
    /// Path relative to the repo root, with `/` separators.
    pub(crate) path: String,
    /// The new content, or `None` to delete.
    pub(crate) content: Option<String>,
}

/// Everything one commit does.
pub(crate) struct Plan {
    pub(crate) changes: Vec<FileChange>,
    /// Subject line, a blank line and the trailers.
    pub(crate) message: String,
}

/// Commit subject: cut to 72 characters, one line.
pub(crate) fn subject(text: &str) -> String {
    one_line(text).chars().take(72).collect()
}

/// Trailer or subject value with newlines turned into spaces.
pub(crate) fn one_line(text: &str) -> String {
    text.replace(['\r', '\n'], " ")
}

fn backend(message: impl Into<String>) -> MemoryError {
    MemoryError::Backend(message.into())
}

/// Run `git` on `root` with hooks and signing off. `Err` carries the exit code and git's first
/// stderr line.
fn git(root: &Path, args: &[&str]) -> Result<String, MemoryError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
        ])
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .map_err(|e| backend(format!("git could not run: {}", e.kind())))?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    let first = stderr.lines().next().unwrap_or("no message");
    let code = output
        .status
        .code()
        .map_or_else(|| "a signal".to_owned(), |c| c.to_string());
    Err(backend(format!(
        "git {} failed (exit {code}): {first}",
        args.first().copied().unwrap_or("")
    )))
}

/// Hold `.git/fogon-memory.lock` exclusively, polling until `wait` has passed.
fn lock(root: &Path, wait: Duration) -> Result<File, MemoryError> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(root.join(".git").join("fogon-memory.lock"))
        .map_err(|e| backend(format!("memory lock could not be opened: {}", e.kind())))?;
    let start = Instant::now();
    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) if start.elapsed() < wait => {
                std::thread::sleep(Duration::from_millis(10));
            }
            Err(TryLockError::WouldBlock) => return Err(backend("memory repo is busy")),
            Err(TryLockError::Error(e)) => {
                return Err(backend(format!("memory lock failed: {}", e.kind())));
            }
        }
    }
}

/// Run `plan`, under the lock, as one commit of exactly the paths it changes.
///
/// `plan` runs with the lock held, so what it reads is what the commit builds on. A path with
/// uncommitted changes refuses the write. If the commit fails the files are put back as they were.
/// Returns what `plan` returned and the short id of the commit.
pub(crate) fn commit<T>(
    root: &Path,
    wait: Duration,
    plan: impl FnOnce() -> Result<(Plan, T), MemoryError>,
) -> Result<(T, String), MemoryError> {
    let _lock = lock(root, wait)?;
    let (plan, value) = plan()?;
    let paths: Vec<&str> = plan.changes.iter().map(|c| c.path.as_str()).collect();
    let mut status_args = vec!["status", "--porcelain", "--untracked-files=all", "--"];
    status_args.extend(&paths);
    let dirty = git(root, &status_args)?;
    if let Some(line) = dirty.lines().next() {
        let path = line.get(3..).unwrap_or(line);
        return Err(MemoryError::Invalid(format!(
            "memory repo has uncommitted changes in {path}; commit or discard them first"
        )));
    }

    let before: Vec<(PathBuf, Option<Vec<u8>>)> = paths
        .iter()
        .map(|p| (root.join(p), fs::read(root.join(p)).ok()))
        .collect();
    let written = apply(root, &plan.changes).and_then(|()| {
        let mut add = vec!["add", "--"];
        add.extend(&paths);
        git(root, &add)?;
        let mut commit = vec!["commit", "--quiet", "-m", plan.message.as_str(), "--"];
        commit.extend(&paths);
        git(root, &commit)
    });
    let sha = written.and_then(|_| git(root, &["rev-parse", "--short", "HEAD"]));
    match sha {
        Ok(sha) => Ok((value, sha.trim().to_owned())),
        Err(e) => {
            restore(root, &paths, &before);
            Err(e)
        }
    }
}

fn apply(root: &Path, changes: &[FileChange]) -> Result<(), MemoryError> {
    for change in changes {
        let path = root.join(&change.path);
        let result = match &change.content {
            Some(text) => path
                .parent()
                .map_or(Ok(()), fs::create_dir_all)
                .and_then(|()| fs::write(&path, text)),
            None => fs::remove_file(&path),
        };
        result.map_err(|e| {
            backend(format!(
                "{} could not be written: {}",
                change.path,
                e.kind()
            ))
        })?;
    }
    Ok(())
}

/// Put files and index back after a failed commit.
fn restore(root: &Path, paths: &[&str], before: &[(PathBuf, Option<Vec<u8>>)]) {
    let mut reset = vec!["reset", "--quiet", "--"];
    reset.extend(paths);
    let _ = git(root, &reset);
    for (path, content) in before {
        let _ = match content {
            Some(bytes) => fs::write(path, bytes),
            None => fs::remove_file(path),
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subjects_are_one_line_and_cut_to_72_characters() {
        assert_eq!(subject(&"é".repeat(100)).chars().count(), 72);
        assert_eq!(subject("a\nb\r\nc"), "a b  c");
        assert_eq!(one_line("x\ny"), "x y");
    }
}
