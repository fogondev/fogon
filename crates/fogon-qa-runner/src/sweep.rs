//! Recovery at start. No handler can catch `kill -9`, a crash or a power loss, so each run leaves a
//! record of who owns its directory under `<run dir>/.fogon/tmp/qa-run/`, and the next run cleans
//! up what a dead runner left: its directory and the emulator it started.

use std::fs;
use std::io;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

/// System tools, by absolute path.
const PS: &str = "/bin/ps";
const KILL: &str = "/bin/kill";
/// A directory with no owner record is only removed after this long (its runner may be writing it).
const NO_OWNER_GRACE: Duration = Duration::from_secs(60);

const OWNER: &str = "owner";
const EMULATOR: &str = "emulator.pid";
const SWEEPING: &str = ".sweeping";

/// What `ps` says about a process.
#[derive(Debug, PartialEq, Eq)]
enum Lookup {
    Gone,
    Found(String),
    /// `ps` could not be asked: assume the process is what it was.
    Unknown,
}

fn ps(pid: u32, field: &str) -> Lookup {
    let out = Command::new(PS)
        .args(["-p", &pid.to_string(), "-o", &format!("{field}=")])
        .env_clear()
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match out {
        Err(_) => Lookup::Unknown,
        Ok(o) => {
            let text = String::from_utf8_lossy(&o.stdout).trim().to_owned();
            match (o.status.code(), text.is_empty()) {
                (Some(0), false) => Lookup::Found(text),
                (Some(0 | 1), _) => Lookup::Gone,
                _ => Lookup::Unknown,
            }
        }
    }
}

fn start_time(pid: u32) -> String {
    match ps(pid, "lstart") {
        Lookup::Found(text) => text,
        _ => String::new(),
    }
}

/// Records the runner as the owner of `run_dir`: its pid and start time, so a reused pid is told
/// from the runner.
pub(crate) fn write_owner(run_dir: &Path) -> io::Result<()> {
    let pid = std::process::id();
    fs::write(run_dir.join(OWNER), format!("{pid}\n{}\n", start_time(pid)))
}

/// Records the emulator the runner started: pid, start time and the exact command line.
pub(crate) fn record_emulator(run_dir: &Path, pid: u32, command: &str) -> io::Result<()> {
    fs::write(
        run_dir.join(EMULATOR),
        format!("{pid}\n{}\n{command}\n", start_time(pid)),
    )
}

/// `pid`, `start time`, rest, from a record file.
fn read_record(path: &Path) -> Option<(u32, String, String)> {
    let text = fs::read_to_string(path).ok()?;
    let mut lines = text.lines();
    let pid = lines.next()?.parse().ok()?;
    let start = lines.next()?.to_owned();
    Some((pid, start, lines.next().unwrap_or("").to_owned()))
}

/// Whether the runner that owns `dir` is alive. `None` when there is no readable owner record.
fn owner_alive(dir: &Path) -> Option<bool> {
    let (pid, start, _) = read_record(&dir.join(OWNER))?;
    Some(match ps(pid, "lstart") {
        Lookup::Gone => false,
        Lookup::Unknown => true,
        Lookup::Found(now) => start.is_empty() || now == start,
    })
}

/// Stops the emulator `dir` recorded, only if the process with that pid still has the start time
/// and the command line recorded: a pid alone proves nothing, pids are reused.
fn stop_orphan_emulator(dir: &Path) {
    let Some((pid, start, command)) = read_record(&dir.join(EMULATOR)) else {
        return;
    };
    let same = !start.is_empty()
        && ps(pid, "lstart") == Lookup::Found(start)
        && ps(pid, "command") == Lookup::Found(command);
    if same {
        let _ = Command::new(KILL)
            .args(["-KILL", &pid.to_string()])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

/// Cleans up every run under `base` (`.../qa-run`) whose runner is dead; returns how many.
/// A run that is alive is never touched. A directory is first renamed to `<name>.sweeping`
/// (atomic), so two runs that start together never both sweep the same one.
pub(crate) fn sweep(base: &Path) -> usize {
    let Ok(entries) = fs::read_dir(base) else {
        return 0;
    };
    let mut cleaned = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_real_dir = fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir());
        if !is_real_dir {
            continue;
        }
        let claimed = if name.ends_with(SWEEPING) {
            path
        } else {
            let abandoned = match owner_alive(&path) {
                Some(alive) => !alive,
                None => fs::metadata(&path)
                    .and_then(|m| m.modified())
                    .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > NO_OWNER_GRACE)),
            };
            let target = path.with_file_name(format!("{name}{SWEEPING}"));
            if !abandoned || fs::rename(&path, &target).is_err() {
                continue;
            }
            target
        };
        stop_orphan_emulator(&claimed);
        if fs::remove_dir_all(&claimed).is_ok() {
            cleaned += 1;
        }
    }
    cleaned
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_process_is_gone() {
        assert_eq!(ps(u32::MAX - 1, "lstart"), Lookup::Gone);
    }

    #[test]
    fn this_process_has_a_start_time() {
        assert_ne!(start_time(std::process::id()), "");
    }
}
