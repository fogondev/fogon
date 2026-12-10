//! Starting `fogond` when none is live (T7, spec "Finding and authenticating to `fogond`").
//!
//! The app never trusts the environment to find the daemon: the binary comes from a fixed list of directories, and it
//! is refused unless it is a regular executable file of this user or root that nobody else can write. The daemon is
//! started with no shell, a cleared environment and its output in `~/.fogon/fogond.log`. What it writes is then read
//! with the same checks as any other connection file (N5): a process we started gets no shortcut.

use std::fs::OpenOptions;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::Manager;

use crate::connection::Processes;
use crate::connection::{Connection, Policy, Reason, SystemProcesses, check, exe_name};

/// The directories searched for `fogond`, in order: `~/.fogon/bin` (where the brigade's `fogon` lives, see the
/// README), then cargo and Homebrew. `PATH` is not consulted (a GUI app has a minimal one, and it
/// is the part of the environment an attacker most easily changes).
pub fn fixed_dirs(home: &Path) -> Vec<PathBuf> {
    vec![
        home.join(".fogon").join("bin"),
        home.join(".cargo").join("bin"),
        PathBuf::from("/opt/homebrew/bin"),
        PathBuf::from("/usr/local/bin"),
    ]
}

/// How long to wait for the daemon to write its connection file.
pub const START_TIMEOUT: Duration = Duration::from_secs(15);
const POLL: Duration = Duration::from_millis(100);

/// One start at a time: a second request waits, then finds the daemon the first one started.
static STARTING: Mutex<()> = Mutex::new(());

/// What a start needs besides the connection check's own settings.
pub struct StartPolicy<'a> {
    /// The connection check, also used to verify the daemon once started.
    pub check: Policy<'a>,
    /// Directories searched for the binary, in order.
    pub dirs: Vec<PathBuf>,
    /// How long to wait for the connection file.
    pub timeout: Duration,
}

/// Finds a trusted `fogond`. Returns its canonical path, or why there is none.
pub fn resolve_binary(
    dirs: &[PathBuf],
    exe_name: &str,
    owner: Option<u32>,
) -> Result<PathBuf, Reason> {
    resolve_binary_with(dirs, exe_name, owner, ADMIN_GID)
}

/// The group of the people who can `sudo` on macOS: a directory they can write widens nothing (Homebrew's default
/// for `/opt/homebrew/bin` is `drwxrwxr-x user admin`). Elsewhere no group gets that allowance.
#[cfg(target_os = "macos")]
const ADMIN_GID: Option<u32> = Some(80);
#[cfg(not(target_os = "macos"))]
const ADMIN_GID: Option<u32> = None;

/// `resolve_binary` with the admin group given, so a test can name one it can create.
fn resolve_binary_with(
    dirs: &[PathBuf],
    exe_name: &str,
    owner: Option<u32>,
    admin_gid: Option<u32>,
) -> Result<PathBuf, Reason> {
    let mut refused = false;
    for dir in dirs {
        let Ok(path) = std::fs::canonicalize(dir.join(exe_name)) else {
            continue;
        };
        if is_trusted_binary(&path, owner, admin_gid) {
            return Ok(path);
        }
        refused = true;
    }
    Err(if refused {
        Reason::UntrustedBinary
    } else {
        Reason::BinaryNotFound
    })
}

/// A regular file, executable, owned by this user or root, writable by its owner only, in a directory of the same kind (its group may write it only when it is the admin group).
#[cfg(unix)]
fn is_trusted_binary(path: &Path, owner: Option<u32>, admin_gid: Option<u32>) -> bool {
    use std::os::unix::fs::MetadataExt;
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    let owned = |m: &std::fs::Metadata| m.uid() == 0 || owner.is_some_and(|uid| m.uid() == uid);
    let file_ok =
        meta.is_file() && owned(&meta) && meta.mode() & 0o022 == 0 && meta.mode() & 0o111 != 0;
    // The directory it lives in decides who can swap it: same rule, for the canonical parent.
    let dir_ok = path
        .parent()
        .and_then(|dir| std::fs::metadata(dir).ok())
        .is_some_and(|dir| {
            let group_ok = dir.mode() & 0o020 == 0 || admin_gid == Some(dir.gid());
            dir.is_dir() && owned(&dir) && dir.mode() & 0o002 == 0 && group_ok
        });
    file_ok && dir_ok
}

#[cfg(not(unix))]
fn is_trusted_binary(_path: &Path, _owner: Option<u32>, _admin_gid: Option<u32>) -> bool {
    false
}

/// Tauri command: finds a live `fogond` or starts one (T7). It is the only way the webview starts a process, and it
/// takes no argument: what runs is decided here, never by the webview.
#[tauri::command]
pub async fn fogond_start(app: tauri::AppHandle) -> Connection {
    let Ok(home) = app.path().home_dir() else {
        return Connection::NotRunning {
            reason: Reason::MissingFile,
        };
    };
    tauri::async_runtime::spawn_blocking(move || {
        let processes = SystemProcesses;
        start(&StartPolicy {
            dirs: fixed_dirs(&home),
            timeout: START_TIMEOUT,
            check: Policy {
                home: &home,
                processes: &processes,
                exe_name: exe_name(),
                owner: processes.current_uid(),
            },
        })
    })
    .await
    .unwrap_or(Connection::NotRunning {
        reason: Reason::StartFailed,
    })
}

/// Returns the live daemon, or starts one and waits for it. Never starts a second one.
pub fn start(policy: &StartPolicy<'_>) -> Connection {
    let _one_at_a_time = STARTING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let current = check(&policy.check);
    match current {
        // A live fogond is never started twice.
        Connection::Ok { .. } => return current,
        // Any other refusal (an unsafe or malformed file) is not ours to overwrite: the user looks at it.
        Connection::NotRunning { reason }
            if !matches!(reason, Reason::MissingFile | Reason::StaleConnectionFile) =>
        {
            return current;
        }
        Connection::NotRunning { .. } => {}
    }
    match launch(policy) {
        Ok(child) => wait_for(policy, child),
        Err(reason) => Connection::NotRunning { reason },
    }
}

fn launch(policy: &StartPolicy<'_>) -> Result<Child, Reason> {
    let binary = resolve_binary(&policy.dirs, policy.check.exe_name, policy.check.owner)?;
    let log = open_log(policy.check.home).ok_or(Reason::StartFailed)?;
    let log_err = log.try_clone().map_err(|_| Reason::StartFailed)?;
    let mut command = Command::new(binary);
    command
        .current_dir(policy.check.home)
        .env_clear()
        .env("HOME", policy.check.home)
        .env("PATH", "/usr/bin:/bin")
        .stdin(Stdio::null())
        .stdout(Stdio::from(log))
        .stderr(Stdio::from(log_err));
    for name in ["USER", "LOGNAME", "LANG", "TMPDIR"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    #[cfg(unix)]
    {
        // Its own process group: closing the app does not signal it.
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    command.spawn().map_err(|_| Reason::StartFailed)
}

/// `~/.fogon/fogond.log`, private to the user, never through a symlink.
fn open_log(home: &Path) -> Option<std::fs::File> {
    let dir = home.join(".fogon");
    #[cfg(unix)]
    {
        use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .ok()?;
        let mut options = OpenOptions::new();
        options
            .create(true)
            .append(true)
            .mode(0o600)
            .custom_flags(libc_o_nofollow());
        let file = options.open(dir.join("fogond.log")).ok()?;
        if !file.metadata().ok()?.is_file() {
            return None;
        }
        file.set_permissions(std::fs::Permissions::from_mode(0o600))
            .ok()?;
        Some(file)
    }
    #[cfg(not(unix))]
    {
        std::fs::create_dir_all(&dir).ok()?;
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join("fogond.log"))
            .ok()
    }
}

/// `O_NOFOLLOW` (no `libc` dependency): 0x100 on macOS and the BSDs; on Linux it depends on the
/// architecture (0o100000 on arm and aarch64, 0o400000 on x86 and most others).
#[cfg(unix)]
const fn libc_o_nofollow() -> i32 {
    if cfg!(any(target_os = "linux", target_os = "android")) {
        if cfg!(any(target_arch = "aarch64", target_arch = "arm")) {
            0o100_000
        } else {
            0o400_000
        }
    } else {
        0x100
    }
}

fn wait_for(policy: &StartPolicy<'_>, mut child: Child) -> Connection {
    let deadline = Instant::now() + policy.timeout;
    loop {
        if let Connection::Ok { .. } = check(&policy.check) {
            // Reap it when it ends, so the app leaves no zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            return check(&policy.check);
        }
        if matches!(child.try_wait(), Ok(Some(_)) | Err(_)) {
            // Another starter may have won the race: a live, verified daemon is the answer, whoever started it.
            let current = check(&policy.check);
            if matches!(current, Connection::Ok { .. }) {
                return current;
            }
            return Connection::NotRunning {
                reason: Reason::StartFailed,
            };
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Connection::NotRunning {
                reason: Reason::StartTimeout,
            };
        }
        std::thread::sleep(POLL);
    }
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

    use std::os::unix::fs::{MetadataExt, PermissionsExt};

    use super::*;
    use crate::connection::{ProcessFacts, Processes};

    /// A unique temporary directory, removed on drop.
    struct Temp(PathBuf);

    impl Temp {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir = std::fs::canonicalize(std::env::temp_dir())
                .unwrap()
                .join(format!("fogon-start-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
        fn uid(&self) -> u32 {
            std::fs::metadata(&self.0).unwrap().uid()
        }
    }

    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    /// Every pid is a live process of this user running `exe`, started long ago.
    struct Everyone {
        exe: PathBuf,
        uid: u32,
    }

    impl Processes for Everyone {
        fn lookup(&self, _pid: u32) -> Option<ProcessFacts> {
            Some(ProcessFacts {
                uid: Some(self.uid),
                exe: Some(self.exe.clone()),
                started: 0,
            })
        }
        fn current_uid(&self) -> Option<u32> {
            Some(self.uid)
        }
    }

    /// Nothing is alive.
    struct Nobody(u32);

    impl Processes for Nobody {
        fn lookup(&self, _pid: u32) -> Option<ProcessFacts> {
            None
        }
        fn current_uid(&self) -> Option<u32> {
            Some(self.0)
        }
    }

    fn write_script(dir: &Path, body: &str, mode: u32) -> PathBuf {
        let path = dir.join("fogond");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    /// A fake daemon: records that it ran, then writes a valid connection file for itself.
    const WRITES_FILE: &str = r#"
echo ran >> "$HOME/started"
mkdir -p "$HOME/.fogon"
umask 077
T=$(printf '0123456789abcdef%.0s' 1 2 3 4)
cat > "$HOME/.fogon/fogond.json" <<JSON
{"schema":"fogon.daemon/v1","url":"http://127.0.0.1:4711","token":"$T","pid":$$,"exe":"$0","started_at":"2020-01-01T00:00:00Z"}
JSON
exec sleep 30
"#;

    struct Setup {
        home: Temp,
        bin: Temp,
    }

    impl Setup {
        fn new(script: &str) -> Self {
            let setup = Self {
                home: Temp::new(),
                bin: Temp::new(),
            };
            write_script(setup.bin.path(), script, 0o755);
            setup
        }
        fn binary(&self) -> PathBuf {
            self.bin.path().join("fogond")
        }
        fn runs(&self) -> usize {
            std::fs::read_to_string(self.home.path().join("started"))
                .map_or(0, |text| text.lines().count())
        }
        fn run(&self, processes: &dyn Processes, timeout: Duration) -> Connection {
            start(&StartPolicy {
                check: Policy {
                    home: self.home.path(),
                    processes,
                    exe_name: "fogond",
                    owner: Some(self.home.uid()),
                },
                dirs: vec![self.bin.path().to_path_buf()],
                timeout,
            })
        }
        fn live(&self) -> Everyone {
            Everyone {
                exe: self.binary(),
                uid: self.home.uid(),
            }
        }
    }

    fn reason(connection: &Connection) -> Reason {
        match connection {
            Connection::NotRunning { reason } => *reason,
            Connection::Ok { .. } => panic!("expected a refusal"),
        }
    }

    /// Stops the fake daemon the test started.
    fn stop(connection: &Connection) {
        if let Connection::Ok { pid, .. } = connection {
            let _ = Command::new("kill").arg(pid.to_string()).status();
        }
    }

    #[test]
    fn it_starts_the_daemon_when_there_is_none_and_verifies_what_it_wrote() {
        let setup = Setup::new(WRITES_FILE);
        let connection = setup.run(&setup.live(), Duration::from_secs(5));
        stop(&connection);
        assert!(
            matches!(connection, Connection::Ok { .. }),
            "{connection:?}"
        );
        assert_eq!(setup.runs(), 1);
    }

    #[test]
    fn it_verifies_a_started_daemon_like_any_other_and_refuses_a_dead_one() {
        // The file is written, but no process answers to its pid: N5 refuses it, and the start times out.
        let setup = Setup::new(WRITES_FILE);
        let connection = setup.run(&Nobody(setup.home.uid()), Duration::from_millis(500));
        assert_eq!(reason(&connection), Reason::StartTimeout);
    }

    #[test]
    fn a_live_daemon_is_never_started_twice() {
        let setup = Setup::new(WRITES_FILE);
        let first = setup.run(&setup.live(), Duration::from_secs(5));
        let second = setup.run(&setup.live(), Duration::from_secs(5));
        stop(&first);
        assert!(matches!(second, Connection::Ok { .. }));
        assert_eq!(setup.runs(), 1, "the second call must not start another");
    }

    #[test]
    fn an_unsafe_connection_file_is_reported_and_nothing_is_started() {
        let setup = Setup::new(WRITES_FILE);
        let dir = setup.home.path().join(".fogon");
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("fogond.json");
        std::fs::write(&file, "{}").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o644)).unwrap();
        let connection = setup.run(&setup.live(), Duration::from_millis(500));
        assert_eq!(reason(&connection), Reason::UnsafeFile);
        assert_eq!(setup.runs(), 0);
    }

    #[test]
    fn a_daemon_that_never_writes_its_file_times_out_and_is_stopped() {
        let setup = Setup::new("echo ran >> \"$HOME/started\"\nexec sleep 30");
        let started = Instant::now();
        let connection = setup.run(&setup.live(), Duration::from_millis(400));
        assert_eq!(reason(&connection), Reason::StartTimeout);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_daemon_that_exits_is_a_failed_start_with_its_output_in_the_log() {
        let setup = Setup::new("echo 'cannot load factory' >&2\nexit 1");
        let connection = setup.run(&setup.live(), Duration::from_secs(5));
        assert_eq!(reason(&connection), Reason::StartFailed);
        let log =
            std::fs::read_to_string(setup.home.path().join(".fogon").join("fogond.log")).unwrap();
        assert!(log.contains("cannot load factory"), "{log}");
        let mode = std::fs::metadata(setup.home.path().join(".fogon").join("fogond.log"))
            .unwrap()
            .mode();
        assert_eq!(mode & 0o077, 0, "the log is private to the user");
    }

    #[test]
    fn the_daemon_runs_with_a_cleared_environment() {
        // `cargo test` puts CARGO_* variables in this process; the daemon must not inherit them.
        let setup = Setup::new("env > \"$HOME/env\"\nexit 1");
        let connection = setup.run(&setup.live(), Duration::from_secs(5));
        assert_eq!(reason(&connection), Reason::StartFailed);
        let seen = std::fs::read_to_string(setup.home.path().join("env")).unwrap();
        assert!(!seen.contains("CARGO_"), "{seen}");
        assert!(seen.contains(&format!("HOME={}", setup.home.path().display())));
        assert!(seen.contains("PATH=/usr/bin:/bin"));
    }

    #[test]
    fn it_resolves_the_first_trusted_binary_in_directory_order() {
        let first = Temp::new();
        let second = Temp::new();
        write_script(second.path(), "exit 0", 0o755);
        let dirs = [first.path().to_path_buf(), second.path().to_path_buf()];
        assert_eq!(
            resolve_binary(&dirs, "fogond", Some(first.uid())),
            Ok(second.path().join("fogond"))
        );
        write_script(first.path(), "exit 0", 0o755);
        assert_eq!(
            resolve_binary(&dirs, "fogond", Some(first.uid())),
            Ok(first.path().join("fogond"))
        );
    }

    #[test]
    fn a_missing_binary_is_not_found() {
        let dir = Temp::new();
        assert_eq!(
            resolve_binary(&[dir.path().to_path_buf()], "fogond", Some(dir.uid())),
            Err(Reason::BinaryNotFound)
        );
    }

    #[test]
    fn it_refuses_a_binary_others_can_write_or_that_is_not_a_plain_executable() {
        for (mode, why) in [
            (0o775, "group-writable"),
            (0o757, "world-writable"),
            (0o644, "not executable"),
        ] {
            let dir = Temp::new();
            write_script(dir.path(), "exit 0", mode);
            assert_eq!(
                resolve_binary(&[dir.path().to_path_buf()], "fogond", Some(dir.uid())),
                Err(Reason::UntrustedBinary),
                "{why}"
            );
        }
        let dir = Temp::new();
        std::fs::create_dir(dir.path().join("fogond")).unwrap();
        assert_eq!(
            resolve_binary(&[dir.path().to_path_buf()], "fogond", Some(dir.uid())),
            Err(Reason::UntrustedBinary),
            "a directory"
        );
    }

    #[test]
    fn it_refuses_a_binary_of_another_user() {
        let dir = Temp::new();
        write_script(dir.path(), "exit 0", 0o755);
        // The file belongs to this user; asking as a different user (not root) refuses it.
        let other = dir.uid().wrapping_add(1).max(1);
        assert_eq!(
            resolve_binary(&[dir.path().to_path_buf()], "fogond", Some(other)),
            Err(Reason::UntrustedBinary)
        );
    }

    #[test]
    fn a_symlink_is_judged_by_its_target() {
        let target_dir = Temp::new();
        let link_dir = Temp::new();
        let target = write_script(target_dir.path(), "exit 0", 0o755);
        std::os::unix::fs::symlink(&target, link_dir.path().join("fogond")).unwrap();
        assert_eq!(
            resolve_binary(
                &[link_dir.path().to_path_buf()],
                "fogond",
                Some(link_dir.uid())
            ),
            Ok(target.clone())
        );
        std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            resolve_binary(
                &[link_dir.path().to_path_buf()],
                "fogond",
                Some(link_dir.uid())
            ),
            Err(Reason::UntrustedBinary)
        );
    }

    #[test]
    fn it_refuses_a_binary_in_a_directory_others_can_write() {
        let dir = Temp::new();
        write_script(dir.path(), "exit 0", 0o755);
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o775)).unwrap();
        assert_eq!(
            resolve_binary(&[dir.path().to_path_buf()], "fogond", Some(dir.uid())),
            Err(Reason::UntrustedBinary),
            "group-writable parent"
        );
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o757)).unwrap();
        assert_eq!(
            resolve_binary(&[dir.path().to_path_buf()], "fogond", Some(dir.uid())),
            Err(Reason::UntrustedBinary),
            "world-writable parent"
        );
    }

    #[test]
    fn a_parent_writable_by_the_admin_group_only_is_allowed() {
        let dir = Temp::new();
        write_script(dir.path(), "exit 0", 0o755);
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o775)).unwrap();
        let gid = std::fs::metadata(dir.path()).unwrap().gid();
        let dirs = [dir.path().to_path_buf()];
        assert_eq!(
            resolve_binary_with(&dirs, "fogond", Some(dir.uid()), Some(gid)),
            Ok(dir.path().join("fogond")),
            "its group is the admin group"
        );
        assert_eq!(
            resolve_binary_with(&dirs, "fogond", Some(dir.uid()), Some(gid + 1)),
            Err(Reason::UntrustedBinary),
            "any other group"
        );
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
        assert_eq!(
            resolve_binary_with(&dirs, "fogond", Some(dir.uid()), Some(gid)),
            Err(Reason::UntrustedBinary),
            "world-writable, even for the admin group"
        );
    }

    /// Alive only from its third lookup on: the first ones happen while the child is still running.
    struct LateLive {
        inner: Everyone,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl Processes for LateLive {
        fn lookup(&self, pid: u32) -> Option<ProcessFacts> {
            let n = self
                .calls
                .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            if n < 2 { None } else { self.inner.lookup(pid) }
        }
        fn current_uid(&self) -> Option<u32> {
            self.inner.current_uid()
        }
    }

    #[test]
    fn a_child_that_exits_while_another_daemon_is_live_returns_that_daemon() {
        // Another starter won the race: this child wrote a valid file, then died with an error.
        let body = WRITES_FILE.replace("exec sleep 30", "sleep 0.15\nexit 1");
        let setup = Setup::new(&body);
        let late = LateLive {
            inner: setup.live(),
            calls: std::sync::atomic::AtomicUsize::new(0),
        };
        let connection = setup.run(&late, Duration::from_secs(5));
        assert!(
            matches!(connection, Connection::Ok { .. }),
            "{connection:?}"
        );
    }

    fn refused_file_starts_nothing(write: impl FnOnce(&Path)) {
        let setup = Setup::new(WRITES_FILE);
        let dir = setup.home.path().join(".fogon");
        std::fs::create_dir_all(&dir).unwrap();
        write(&dir.join("fogond.json"));
        let connection = setup.run(&setup.live(), Duration::from_secs(2));
        assert!(matches!(connection, Connection::NotRunning { .. }));
        assert_eq!(setup.runs(), 0);
    }

    #[test]
    fn a_malformed_connection_file_starts_nothing() {
        refused_file_starts_nothing(|path| {
            std::fs::write(path, "{not json").unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        });
    }

    #[test]
    fn an_oversize_connection_file_starts_nothing() {
        refused_file_starts_nothing(|path| {
            std::fs::write(path, vec![b' '; 5000]).unwrap();
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
        });
    }

    #[test]
    fn a_symlinked_connection_file_starts_nothing() {
        refused_file_starts_nothing(|path| {
            let target = path.with_file_name("elsewhere.json");
            std::fs::write(&target, "{}").unwrap();
            std::os::unix::fs::symlink(&target, path).unwrap();
        });
    }

    #[test]
    fn the_log_is_not_opened_through_a_symlink_and_the_directory_is_private() {
        let home = Temp::new();
        let dir = home.path().join(".fogon");
        let file = open_log(home.path()).unwrap();
        drop(file);
        assert_eq!(std::fs::metadata(&dir).unwrap().mode() & 0o077, 0);
        let log = dir.join("fogond.log");
        std::fs::set_permissions(&log, std::fs::Permissions::from_mode(0o666)).unwrap();
        drop(open_log(home.path()).unwrap());
        assert_eq!(
            std::fs::metadata(&log).unwrap().mode() & 0o077,
            0,
            "tightened"
        );
        std::fs::remove_file(&log).unwrap();
        let target = home.path().join("target");
        std::fs::write(&target, "").unwrap();
        std::os::unix::fs::symlink(&target, &log).unwrap();
        assert!(open_log(home.path()).is_none());
    }

    #[test]
    fn the_search_list_is_fixed_and_never_the_path() {
        let dirs = fixed_dirs(Path::new("/home/u"));
        assert_eq!(
            dirs,
            [
                PathBuf::from("/home/u/.fogon/bin"),
                PathBuf::from("/home/u/.cargo/bin"),
                PathBuf::from("/opt/homebrew/bin"),
                PathBuf::from("/usr/local/bin"),
            ]
        );
    }
}
