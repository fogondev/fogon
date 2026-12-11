//! `fogon prepare-run`: the `UserPromptSubmit` hook of the agents (D70). Claude Code runs it
//! outside the agent's sandbox before every turn; it clones each project repository the run
//! directory lacks, so the agent never has to write `.git/config` or `.git/hooks`, which its
//! sandbox protects.
//!
//! The run directory is the session's project directory (`CLAUDE_PROJECT_DIR`), never the
//! event's `cwd`, which the agent moves with `cd` (CISO Q1); it must be canonical, so no symlink
//! leads it elsewhere. Each clone is built in a private staging directory the sandbox cannot
//! reach and moved into the run directory with one `rename`, so no link planted meanwhile can
//! steer where git writes. It never runs git on a path that already exists, and never fails
//! the turn: every problem is one line on stderr and exit 0.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use fogon_core::shared::domain::check_repo_url;

/// A hook event is a few kilobytes; the prompt can be longer, but nothing near this.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// Where a hook runs: the session's project directory and the agent user's home.
pub(crate) struct Place<'a> {
    /// `CLAUDE_PROJECT_DIR`.
    pub(crate) project: Option<&'a str>,
    /// `HOME`.
    pub(crate) home: Option<&'a str>,
    /// `FOGON_PREPARE_RUN_STAGING`: the staging area, when it must sit on the run directory's
    /// filesystem (D82: inside a sandbox the run directory is a mount of the host's disk).
    pub(crate) staging: Option<&'a str>,
}

/// Reads (and ignores) the hook event on `stdin`, then clones every missing repository of
/// `repos` into the project directory, reporting each clone on `out` (Claude Code adds it to
/// the agent's context).
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    stdin: &mut dyn Read,
    repos: &[String],
    place: &Place<'_>,
) -> ExitCode {
    // Claude Code writes the event whatever the hook does with it; read it so it never blocks.
    let _ = std::io::copy(&mut stdin.take(MAX_EVENT_BYTES), &mut std::io::sink());
    let dirs = run_directory(place.project).and_then(|dir| Ok((dir, staging(place)?)));
    let (dir, staging) = match dirs {
        Ok(dirs) => dirs,
        Err(reason) => {
            let _ = writeln!(err, "fogon prepare-run: {reason}; nothing cloned");
            return ExitCode::SUCCESS;
        }
    };
    for url in repos {
        match prepare(&dir, &staging, url) {
            Ok(Some(path)) => {
                let _ = writeln!(out, "fogon: cloned {url} into {} (D70)", path.display());
            }
            Ok(None) => {}
            Err(reason) => {
                let _ = writeln!(err, "fogon prepare-run: {url} not cloned: {reason}");
            }
        }
    }
    ExitCode::SUCCESS
}

/// The project directory: set, absolute, an existing directory, and canonical.
fn run_directory(project: Option<&str>) -> Result<PathBuf, String> {
    let dir = PathBuf::from(project.ok_or("CLAUDE_PROJECT_DIR is not set")?);
    if !dir.is_absolute() {
        return Err("CLAUDE_PROJECT_DIR is not absolute".to_owned());
    }
    match dir.canonicalize() {
        Ok(canonical) if canonical == dir && canonical.is_dir() => Ok(dir),
        Ok(_) => Err("CLAUDE_PROJECT_DIR is not a canonical directory".to_owned()),
        Err(_) => Err("CLAUDE_PROJECT_DIR does not exist".to_owned()),
    }
}

/// `<home>/.fogon/run/prepare-run`, private to the agent user: outside every sandbox's writes.
/// `FOGON_PREPARE_RUN_STAGING` replaces it, with the same checks.
fn staging(place: &Place<'_>) -> Result<PathBuf, String> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    let dir = if let Some(staging) = place.staging {
        let dir = PathBuf::from(staging);
        if !dir.is_absolute() {
            return Err("FOGON_PREPARE_RUN_STAGING is not absolute".to_owned());
        }
        dir
    } else {
        PathBuf::from(place.home.ok_or("HOME is not set")?).join(".fogon/run/prepare-run")
    };
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .map_err(|e| format!("cannot create {}: {}", dir.display(), e.kind()))?;
    let meta = std::fs::symlink_metadata(&dir).map_err(|e| e.to_string())?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err(format!("{} is not a private directory", dir.display()));
    }
    remove_stale(&dir);
    Ok(dir)
}

/// Claude Code kills the hook after its timeout (300 s in the settings); a copy left that much
/// older belongs to no running clone (CISO Q3).
const STALE_AFTER: std::time::Duration = std::time::Duration::from_secs(600);

/// Removes the staging copies of clones that a timeout killed; younger ones may be in use.
fn remove_stale(staging: &Path) {
    let Ok(entries) = std::fs::read_dir(staging) else {
        return;
    };
    for entry in entries.flatten() {
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if age.is_some_and(|age| age > STALE_AFTER) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The directory a clone of `url` goes into: its last path segment without `.git`, a plain name.
fn clone_name(url: &str) -> Result<&str, String> {
    check_repo_url(url).map_err(str::to_owned)?;
    let last = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let name = last.strip_suffix(".git").unwrap_or(last);
    let plain = !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if plain {
        Ok(name)
    } else {
        Err(format!("no plain directory name in {url}"))
    }
}

/// Clones `url` into `dir` unless its directory exists; the new clone's path when it cloned.
/// git writes only under `staging`; the finished clone enters `dir` with one `rename`, which
/// never follows a link that took the target's place.
fn prepare(dir: &Path, staging: &Path, url: &str) -> Result<Option<PathBuf>, String> {
    let target = dir.join(clone_name(url)?);
    // `symlink_metadata`: a dangling link is something the agent put there, too.
    if std::fs::symlink_metadata(&target).is_ok() {
        return Ok(None);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let built = staging.join(format!("{}-{nanos}", std::process::id()));
    let result = clone(url, &built).and_then(|()| {
        std::fs::rename(&built, &target)
            .map_err(|e| format!("cannot move the clone into place: {}", e.kind()))
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&built);
    }
    result.map(|()| Some(target))
}

/// `git clone` into `into`, which must not exist; an empty template: no sample hooks, nothing
/// from `init.templateDir`.
fn clone(url: &str, into: &Path) -> Result<(), String> {
    let output = Command::new("git")
        .args(["clone", "--quiet", "--template=", "--", url])
        .arg(into)
        .current_dir("/")
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(reason
            .lines()
            .last()
            .unwrap_or("git clone failed")
            .to_owned())
    }
}
