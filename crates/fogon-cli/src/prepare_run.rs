//! `fogon prepare-run`: the `UserPromptSubmit` hook of the agents (D70). Claude Code runs it
//! outside the role's sandbox before every turn; it clones each project repository the run
//! directory lacks, so the role never has to write `.git/config` or `.git/hooks`, which its
//! sandbox protects.
//!
//! It never runs git on a path that already exists: whatever is there may be the role's work,
//! and a role-written `.git` must never reach a git that runs outside the sandbox. It never
//! fails the turn either: every problem is one line on stderr and exit 0.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};

use fogon_core::shared::domain::check_repo_url;

/// A hook event is a few kilobytes; the prompt can be longer, but nothing near this.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// Reads the hook event from `stdin` and clones every missing repository of `repos` into its
/// `cwd`, reporting each clone on `out` (Claude Code adds it to the role's context).
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    stdin: &mut dyn Read,
    repos: &[String],
) -> ExitCode {
    let dir = match run_directory(stdin) {
        Ok(dir) => dir,
        Err(reason) => {
            let _ = writeln!(err, "fogon prepare-run: {reason}; nothing cloned");
            return ExitCode::SUCCESS;
        }
    };
    for url in repos {
        match prepare(&dir, url) {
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

/// The event's working directory: absolute and an existing directory.
fn run_directory(stdin: &mut dyn Read) -> Result<PathBuf, String> {
    let mut text = String::new();
    stdin
        .take(MAX_EVENT_BYTES)
        .read_to_string(&mut text)
        .map_err(|_| "cannot read the hook event".to_owned())?;
    let event: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "the hook event is not JSON".to_owned())?;
    let cwd = event
        .get("cwd")
        .and_then(serde_json::Value::as_str)
        .map(PathBuf::from)
        .ok_or_else(|| "the hook event has no cwd".to_owned())?;
    if !cwd.is_absolute() {
        return Err("the hook's cwd is not absolute".to_owned());
    }
    if !std::fs::metadata(&cwd).is_ok_and(|m| m.is_dir()) {
        return Err("the hook's cwd is not a directory".to_owned());
    }
    Ok(cwd)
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
fn prepare(dir: &Path, url: &str) -> Result<Option<PathBuf>, String> {
    let target = dir.join(clone_name(url)?);
    // `symlink_metadata`: a dangling link is something the role put there, too.
    if std::fs::symlink_metadata(&target).is_ok() {
        return Ok(None);
    }
    // An empty template: no sample hooks, nothing from `init.templateDir`.
    let output = Command::new("git")
        .args(["clone", "--quiet", "--template=", "--", url])
        .arg(&target)
        .current_dir(dir)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if output.status.success() {
        Ok(Some(target))
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(reason
            .lines()
            .last()
            .unwrap_or("git clone failed")
            .to_owned())
    }
}
