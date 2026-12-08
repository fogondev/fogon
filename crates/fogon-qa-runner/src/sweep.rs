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
/// The only executable the sweep ever stops.
const EMULATOR_NAME: &str = "fogon-multica-emulator";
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

/// Writes a record file read-only (0400), never through a symlink or over a file.
fn write_record(path: &Path, text: &str) -> io::Result<()> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o400)
        .open(path)?
        .write_all(text.as_bytes())
}

/// Records the runner as the owner of `run_dir`: its pid and start time, so a reused pid is told
/// from the runner.
pub(crate) fn write_owner(run_dir: &Path) -> io::Result<()> {
    let pid = std::process::id();
    write_record(
        &run_dir.join(OWNER),
        &format!("{pid}\n{}\n", start_time(pid)),
    )
}

/// Records the emulator the runner started: pid, start time and the exact command line. The sweep
/// trusts none of it on its own (see [`stop_orphan_emulator`]): any agent that may write under
/// `.fogon/tmp/` can forge a record.
pub(crate) fn record_emulator(run_dir: &Path, pid: u32, command: &str) -> io::Result<()> {
    write_record(
        &run_dir.join(EMULATOR),
        &format!("{pid}\n{}\n{command}\n", start_time(pid)),
    )
}

/// `pid`, `start time`, rest, from a record file: a real read-only regular file, not a symlink.
fn read_record(path: &Path) -> Option<(u32, String, String)> {
    use std::os::unix::fs::PermissionsExt as _;
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || meta.permissions().mode() & 0o222 != 0 {
        return None;
    }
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

/// Whether the live process `pid` is a `fogon-multica-emulator` from this run directory: judged
/// from the process itself, never from the record. Its command line must be exactly
/// `<exe> --seed <seed>`; the executable is named `fogon-multica-emulator`, and both it and the
/// seed, canonicalized, lie inside `run_root`. Where `/proc` exists, the real executable must be
/// the one the command line names.
fn is_our_emulator(pid: u32, run_root: &Path) -> bool {
    let Lookup::Found(command) = ps(pid, "command") else {
        return false;
    };
    let parts: Vec<&str> = command.split(' ').collect();
    // `<exe> --seed <seed>`, with `--socket <path>` when it listens on a Unix socket.
    let (exe, seed) = match parts.as_slice() {
        [exe, "--seed", seed] => (exe, seed),
        [exe, "--seed", seed, "--socket", socket]
            if Path::new(socket)
                .file_name()
                .is_some_and(|n| n == "multica.sock") =>
        {
            (exe, seed)
        }
        _ => return false,
    };
    let inside = |p: &str| fs::canonicalize(p).is_ok_and(|real| real.starts_with(run_root));
    // The emulator is a binary of the runner's own clone, in the system temporary directory.
    let in_clone = |p: &str| {
        let tmp = fs::canonicalize(std::env::temp_dir()).unwrap_or_default();
        fs::canonicalize(p).is_ok_and(|real| {
            real.strip_prefix(&tmp).is_ok_and(|rest| {
                rest.components().next().is_some_and(|first| {
                    first
                        .as_os_str()
                        .to_string_lossy()
                        .starts_with(CLONE_PREFIX)
                })
            })
        })
    };
    let named = Path::new(exe)
        .file_name()
        .is_some_and(|n| n == EMULATOR_NAME);
    let real_exe = fs::read_link(format!("/proc/{pid}/exe"));
    let proc_agrees = real_exe.is_err()
        || real_exe
            .ok()
            .zip(fs::canonicalize(exe).ok())
            .is_some_and(|(live, named)| live == named);
    named && (inside(exe) || in_clone(exe)) && inside(seed) && proc_agrees
}

/// Stops the emulator `dir` recorded, only if the process with that pid is still the one that was
/// started (same start time, same command line as recorded) and is itself a
/// `fogon-multica-emulator` of `run_root`. The record can be forged by anyone who may write under
/// `.fogon/tmp/`, so the record alone never decides: a pid alone proves nothing either.
fn stop_orphan_emulator(dir: &Path, run_root: &Path) {
    let Some((pid, start, command)) = read_record(&dir.join(EMULATOR)) else {
        return;
    };
    let same = !start.is_empty()
        && ps(pid, "lstart") == Lookup::Found(start)
        && ps(pid, "command") == Lookup::Found(command)
        && is_our_emulator(pid, run_root);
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

/// Cleans up every run under `base` (`<run dir>/.fogon/tmp/qa-run`) whose runner is dead; returns
/// how many. A run that is alive is never touched. A directory is first renamed to
/// `<name>.sweeping` (atomic), so two runs that start together never both sweep the same one.
///
/// Anyone who may write under `.fogon/tmp/` can plant a symlink at `.fogon`, `tmp` or `qa-run`, so
/// the chain is walked first and nothing is swept (an error says why) unless all three are real
/// directories.
///
/// # Errors
/// A one-line reason when the chain is not made of real directories.
pub(crate) fn sweep(base: &Path) -> Result<usize, String> {
    let mut chain: Vec<&Path> = base.ancestors().take(3).collect();
    chain.reverse();
    for dir in chain {
        match fs::symlink_metadata(dir) {
            Err(_) => return Ok(0),
            Ok(m) if m.is_dir() => {}
            Ok(_) => {
                return Err(format!("{} is a symlink or not a directory", dir.display()));
            }
        }
    }
    let run_root = base.ancestors().nth(3).unwrap_or(base).to_path_buf();
    let Ok(entries) = fs::read_dir(base) else {
        return Ok(0);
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
        stop_orphan_emulator(&claimed, &run_root);
        if fs::remove_dir_all(&claimed).is_ok() {
            cleaned += 1;
        }
    }
    Ok(cleaned)
}

/// Removes the socket directories of dead runners under `root` (`~/.fogon/run/qa-sockets`);
/// returns how many. QA's sandbox can write there, so everything in it is untrusted: the root must
/// itself be a real directory of `uid` closed to others, only entries named exactly like the
/// runner's (16 hex digits) that are real directories of `uid` are considered, and removal never
/// follows a symlink. A forged owner record can at most make the runner delete another run's
/// directory, which any QA code can already do.
pub(crate) fn sweep_sockets(root: &Path, uid: u32) -> usize {
    use std::os::unix::fs::MetadataExt as _;
    let real_root = fs::symlink_metadata(root)
        .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o777 == 0o700);
    if !real_root {
        return 0;
    }
    let Ok(entries) = fs::read_dir(root) else {
        return 0;
    };
    let mut cleaned = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let named = crate::sockets::is_run_name(&entry.file_name().to_string_lossy());
        let ours = named && fs::symlink_metadata(&path).is_ok_and(|m| m.is_dir() && m.uid() == uid);
        if !ours {
            continue;
        }
        let abandoned = match owner_alive(&path) {
            Some(alive) => !alive,
            None => fs::metadata(&path)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > NO_OWNER_GRACE)),
        };
        if abandoned && fs::remove_dir_all(&path).is_ok() {
            cleaned += 1;
        }
    }
    cleaned
}

/// The name every clone directory of the runner starts with.
pub(crate) const CLONE_PREFIX: &str = "fogon-qa-clone-";

/// Removes the clone directories in `tmp` (the system temporary directory) whose runner is dead.
/// Only a real directory with the runner's prefix, owned by `uid` and mode 0700, is touched.
pub(crate) fn sweep_clones(tmp: &Path, uid: u32) -> usize {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(entries) = fs::read_dir(tmp) else {
        return 0;
    };
    let mut cleaned = 0;
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = entry
            .file_name()
            .to_string_lossy()
            .starts_with(CLONE_PREFIX)
            && fs::symlink_metadata(&path)
                .is_ok_and(|m| m.is_dir() && m.uid() == uid && m.mode() & 0o777 == 0o700);
        if !ours {
            continue;
        }
        let abandoned = match owner_alive(&path) {
            Some(alive) => !alive,
            None => fs::metadata(&path)
                .and_then(|m| m.modified())
                .is_ok_and(|t| t.elapsed().is_ok_and(|age| age > NO_OWNER_GRACE)),
        };
        if abandoned && fs::remove_dir_all(&path).is_ok() {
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

    /// A socket directory `name` under `root` with an owner record for `pid`.
    fn socket_dir(root: &Path, name: &str, pid: u32) -> std::path::PathBuf {
        use std::os::unix::fs::DirBuilderExt as _;
        let dir = root.join(name);
        fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let start = if pid == std::process::id() {
            start_time(pid)
        } else {
            String::new()
        };
        write_record(&dir.join(OWNER), &format!("{pid}\n{start}\n")).unwrap();
        dir
    }

    #[test]
    fn the_socket_sweep_removes_only_the_directories_of_dead_runners() {
        use std::os::unix::fs::{DirBuilderExt as _, MetadataExt as _, symlink};
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("qa-sockets");
        fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
        let uid = fs::metadata(&root).unwrap().uid();
        let dead = socket_dir(&root, "0123456789abcdef", u32::MAX - 1);
        let alive = socket_dir(&root, "fedcba9876543210", std::process::id());
        // Planted by code in QA's sandbox: a bad name, a symlink to a victim and a plain file.
        let bad_name = socket_dir(&root, "not-a-run-name", u32::MAX - 1);
        let victim = tmp.path().join("victim");
        fs::create_dir(&victim).unwrap();
        fs::write(victim.join("keep"), "x").unwrap();
        symlink(&victim, root.join("aaaaaaaaaaaaaaaa")).unwrap();
        fs::write(root.join("bbbbbbbbbbbbbbbb"), "x").unwrap();
        assert_eq!(sweep_sockets(&root, uid), 1);
        assert!(!dead.exists());
        assert!(alive.exists() && bad_name.exists());
        assert!(victim.join("keep").exists());
        assert!(root.join("bbbbbbbbbbbbbbbb").exists());
    }

    #[test]
    fn the_socket_sweep_refuses_a_root_that_is_a_symlink_open_or_someone_elses() {
        use std::os::unix::fs::{
            DirBuilderExt as _, MetadataExt as _, PermissionsExt as _, symlink,
        };
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::DirBuilder::new().mode(0o700).create(&real).unwrap();
        let uid = fs::metadata(&real).unwrap().uid();
        let stale = socket_dir(&real, "0123456789abcdef", u32::MAX - 1);
        let link = tmp.path().join("link");
        symlink(&real, &link).unwrap();
        assert_eq!(sweep_sockets(&link, uid), 0);
        assert_eq!(sweep_sockets(&real, uid.wrapping_add(1)), 0);
        fs::set_permissions(&real, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(sweep_sockets(&real, uid), 0);
        assert!(stale.exists());
        assert_eq!(sweep_sockets(&tmp.path().join("missing"), uid), 0);
    }

    #[test]
    fn this_process_has_a_start_time() {
        assert_ne!(start_time(std::process::id()), "");
    }
}
