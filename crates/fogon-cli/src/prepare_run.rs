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
use std::process::ExitCode;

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
    let dir = if let Some(staging) = place.staging {
        let dir = PathBuf::from(staging);
        if !dir.is_absolute() {
            return Err("FOGON_PREPARE_RUN_STAGING is not absolute".to_owned());
        }
        dir
    } else {
        PathBuf::from(place.home.ok_or("HOME is not set")?).join(".fogon/run/prepare-run")
    };
    fogon_launcher::workspace::private_dir(&dir)?;
    Ok(dir)
}

/// Clones `url` into `dir` unless its directory exists (the runtime's workspace logic).
fn prepare(dir: &Path, staging: &Path, url: &str) -> Result<Option<PathBuf>, String> {
    fogon_launcher::workspace::clone_missing(dir, staging, url, &[])
}
