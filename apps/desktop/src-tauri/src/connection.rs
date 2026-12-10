//! The one custom command, `fogond_connection` (spec "Finding and authenticating to `fogond`", CISO N5).
//!
//! It reads `~/.fogon/fogond.json`, refuses a file that is not private to the user or is not well formed, and checks
//! that the process it names is a live `fogond` owned by this user. Only then does it hand the URL and the token to
//! the webview. The token never appears in a `Debug` output or an error.

use std::fmt;
use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
use tauri::Manager;

/// The schema name the daemon writes.
const SCHEMA: &str = "fogon.daemon/v1";
/// The largest connection file accepted.
const MAX_FILE_BYTES: u64 = 4096;
/// How much later than `started_at` the process may have started (clock rounding of the file).
const START_TOLERANCE_SECS: u64 = 1;

/// The token, shown as `[redacted]` by `Debug` (N5).
#[derive(Serialize, PartialEq, Eq, Clone)]
#[serde(transparent)]
pub struct Token(String);

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[redacted]")
    }
}

/// The answer of `fogond_connection`.
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum Connection {
    /// A live `fogond` of this user.
    Ok {
        /// `http://127.0.0.1:<port>`.
        url: String,
        /// The bearer token (redacted in `Debug`).
        token: Token,
        /// The daemon's process id.
        pid: u32,
        /// When the daemon started (RFC 3339).
        started_at: String,
    },
    /// No usable daemon; `reason` is a stable code.
    NotRunning {
        /// Why: a stable reason code.
        reason: Reason,
    },
}

/// Why there is no connection. Stable codes: the webview maps them to words.
#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// There is no connection file.
    MissingFile,
    /// The file cannot be read.
    Unreadable,
    /// The file is not a regular file of this user with mode 0600.
    UnsafeFile,
    /// The file is over 4 KiB.
    TooLarge,
    /// The file is not `fogon.daemon/v1`.
    BadSchema,
    /// The `url` is not `http://127.0.0.1:<port>`.
    BadUrl,
    /// The token is not 64 lowercase hex characters.
    BadToken,
    /// The process the file names is not a live `fogond` of this user that started before the file.
    StaleConnectionFile,
    /// Starting the daemon: no `fogond` in the fixed directories.
    BinaryNotFound,
    /// Starting the daemon: a `fogond` was found but is not a plain executable of this user or root that others cannot write.
    UntrustedBinary,
    /// Starting the daemon: it could not be launched, or it exited before it was ready (see `~/.fogon/fogond.log`).
    StartFailed,
    /// Starting the daemon: it did not write its connection file in time (see `~/.fogon/fogond.log`).
    StartTimeout,
}

/// What the process check needs to know about one process.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessFacts {
    /// Owner user id (`None` where the platform has none).
    pub uid: Option<u32>,
    /// The executable path, when known.
    pub exe: Option<PathBuf>,
    /// Start time, seconds since the Unix epoch.
    pub started: u64,
}

/// A source of process facts; the real one is `sysinfo`, tests use a fake.
pub trait Processes {
    /// The facts of `pid` when it is alive.
    fn lookup(&self, pid: u32) -> Option<ProcessFacts>;
    /// The user id of this process.
    fn current_uid(&self) -> Option<u32>;
}

/// `sysinfo`-backed process facts.
pub struct SystemProcesses;

impl SystemProcesses {
    fn facts(pid: u32) -> Option<ProcessFacts> {
        let pid = Pid::from_u32(pid);
        let mut system = System::new().ok()?;
        let kind = ProcessRefreshKind::nothing()
            .with_user(UpdateKind::Always)
            .with_exe(UpdateKind::Always);
        system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, kind);
        let process = system.process(pid)?;
        Some(ProcessFacts {
            uid: process.user_id().map(|uid| **uid),
            exe: process.exe().map(Path::to_path_buf),
            started: process.start_time(),
        })
    }
}

impl Processes for SystemProcesses {
    fn lookup(&self, pid: u32) -> Option<ProcessFacts> {
        Self::facts(pid)
    }

    fn current_uid(&self) -> Option<u32> {
        Self::facts(std::process::id())?.uid
    }
}

/// The settings a check runs with; tests change them (the executable name of the test binary, a simulated owner).
pub struct Policy<'a> {
    /// The user's home directory.
    pub home: &'a Path,
    /// The processes source.
    pub processes: &'a dyn Processes,
    /// The expected file name of the daemon executable.
    pub exe_name: &'a str,
    /// The owner the file must have (the current user's uid).
    pub owner: Option<u32>,
}

#[derive(Deserialize)]
struct FileContent {
    schema: String,
    url: String,
    token: String,
    pid: u32,
    exe: String,
    started_at: String,
}

/// Finds and verifies the local `fogond`.
#[must_use]
pub fn check(policy: &Policy<'_>) -> Connection {
    match verify(policy) {
        Ok(connection) => connection,
        Err(reason) => Connection::NotRunning { reason },
    }
}

fn verify(policy: &Policy<'_>) -> Result<Connection, Reason> {
    let content = read_file(
        &policy.home.join(".fogon").join("fogond.json"),
        policy.owner,
    )?;
    if content.schema != SCHEMA {
        return Err(Reason::BadSchema);
    }
    if !is_loopback_url(&content.url) {
        return Err(Reason::BadUrl);
    }
    if !is_token(&content.token) {
        return Err(Reason::BadToken);
    }
    let started_at = parse_rfc3339(&content.started_at).ok_or(Reason::BadSchema)?;
    check_process(policy, &content, started_at)?;
    Ok(Connection::Ok {
        url: content.url,
        token: Token(content.token),
        pid: content.pid,
        started_at: content.started_at,
    })
}

fn read_file(path: &Path, owner: Option<u32>) -> Result<FileContent, Reason> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Err(Reason::MissingFile);
        }
        Err(_) => return Err(Reason::Unreadable),
    };
    if !meta.is_file() || !is_private_to(&meta, owner) {
        return Err(Reason::UnsafeFile);
    }
    if meta.len() > MAX_FILE_BYTES {
        return Err(Reason::TooLarge);
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_FILE_BYTES + 1).read_to_string(&mut text))
        .map_err(|_| Reason::Unreadable)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(Reason::TooLarge);
    }
    serde_json::from_str(&text).map_err(|_| Reason::BadSchema)
}

#[cfg(unix)]
fn is_private_to(meta: &std::fs::Metadata, owner: Option<u32>) -> bool {
    use std::os::unix::fs::MetadataExt;
    meta.mode() & 0o077 == 0 && owner.is_some_and(|uid| meta.uid() == uid)
}

#[cfg(not(unix))]
fn is_private_to(_meta: &std::fs::Metadata, _owner: Option<u32>) -> bool {
    true
}

fn check_process(policy: &Policy<'_>, file: &FileContent, started_at: u64) -> Result<(), Reason> {
    let facts = policy
        .processes
        .lookup(file.pid)
        .ok_or(Reason::StaleConnectionFile)?;
    let same_owner = facts.uid.is_some() && facts.uid == policy.processes.current_uid();
    let exe_matches = facts
        .exe
        .as_deref()
        .zip(std::fs::canonicalize(&file.exe).ok())
        .is_some_and(|(live, recorded)| {
            std::fs::canonicalize(live).is_ok_and(|live| live == recorded)
                && recorded
                    .file_name()
                    .is_some_and(|name| name == policy.exe_name)
        });
    let started_in_time = facts.started <= started_at + START_TOLERANCE_SECS;
    if same_owner && exe_matches && started_in_time {
        Ok(())
    } else {
        Err(Reason::StaleConnectionFile)
    }
}

fn is_loopback_url(url: &str) -> bool {
    url.strip_prefix("http://127.0.0.1:").is_some_and(|port| {
        !port.starts_with('0')
            && port.bytes().all(|b| b.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|p| p > 0)
    })
}

fn is_token(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// `YYYY-MM-DDTHH:MM:SS[.fff]Z` as seconds since the epoch.
fn parse_rfc3339(text: &str) -> Option<u64> {
    let text = text.strip_suffix('Z')?;
    let (date, time) = text.split_once('T')?;
    let mut date = date.split('-').map(|part| part.parse::<i64>().ok());
    let (year, month, day) = (date.next()??, date.next()??, date.next()??);
    let time = time.split('.').next()?;
    let mut time = time.split(':').map(|part| part.parse::<i64>().ok());
    let (hour, minute, second) = (time.next()??, time.next()??, time.next()??);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from civil (Howard Hinnant's algorithm).
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let year_of_era = year - era * 400;
    let month_index = (month + 9) % 12;
    let day_of_year = (153 * month_index + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    u64::try_from(days * 86_400 + hour * 3600 + minute * 60 + second).ok()
}

pub(crate) fn exe_name() -> &'static str {
    if cfg!(windows) {
        "fogond.exe"
    } else {
        "fogond"
    }
}

/// Tauri command wrapper.
#[tauri::command]
pub fn fogond_connection(app: tauri::AppHandle) -> Connection {
    let Ok(home) = app.path().home_dir() else {
        return Connection::NotRunning {
            reason: Reason::MissingFile,
        };
    };
    let processes = SystemProcesses;
    let owner = processes.current_uid();
    check(&Policy {
        home: &home,
        processes: &processes,
        exe_name: exe_name(),
        owner,
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

    use std::os::unix::fs::PermissionsExt;

    use super::*;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    /// A unique temporary directory, removed on drop.
    struct TempHome(PathBuf);

    impl TempHome {
        fn new() -> Self {
            static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let dir =
                std::env::temp_dir().join(format!("fogon-desktop-{}-{n}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct Fake {
        facts: Option<ProcessFacts>,
        uid: Option<u32>,
    }

    impl Processes for Fake {
        fn lookup(&self, _pid: u32) -> Option<ProcessFacts> {
            self.facts.clone()
        }
        fn current_uid(&self) -> Option<u32> {
            self.uid
        }
    }

    fn own_exe() -> PathBuf {
        std::fs::canonicalize(std::env::current_exe().unwrap()).unwrap()
    }

    fn own_name() -> String {
        own_exe()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .into_owned()
    }

    fn own_uid() -> u32 {
        SystemProcesses
            .current_uid()
            .expect("the test process has an owner")
    }

    /// A temporary home holding a connection file with `mutate` applied to a valid body.
    fn home_with(mode: u32, mutate: impl FnOnce(&mut serde_json::Value)) -> TempHome {
        let home = TempHome::new();
        let facts = SystemProcesses::facts(std::process::id()).unwrap();
        let mut body = serde_json::json!({
            "schema": SCHEMA,
            "url": "http://127.0.0.1:4711",
            "token": TOKEN,
            "pid": std::process::id(),
            "exe": own_exe(),
            "started_at": format_epoch(facts.started),
        });
        mutate(&mut body);
        let dir = home.path().join(".fogon");
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("fogond.json");
        std::fs::write(&file, body.to_string()).unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(mode)).unwrap();
        home
    }

    fn format_epoch(secs: u64) -> String {
        // The inverse of `parse_rfc3339`, by search over days: enough for tests.
        let (days, rest) = (secs / 86_400, secs % 86_400);
        let mut year = 1970;
        let mut left = days;
        loop {
            let length = if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) {
                366
            } else {
                365
            };
            if left < length {
                break;
            }
            left -= length;
            year += 1;
        }
        for month in 1..=12_u64 {
            for day in 1..=31_u64 {
                let text = format!(
                    "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
                    rest / 3600,
                    rest % 3600 / 60,
                    rest % 60
                );
                if parse_rfc3339(&text) == Some(days * 86_400 + rest) {
                    return text;
                }
            }
        }
        unreachable!("every day of a year is covered")
    }

    fn run(home: &TempHome, processes: &dyn Processes, owner: Option<u32>) -> Connection {
        check(&Policy {
            home: home.path(),
            processes,
            exe_name: &own_name(),
            owner,
        })
    }

    fn refusal(connection: &Connection) -> Reason {
        match connection {
            Connection::NotRunning { reason } => *reason,
            Connection::Ok { .. } => panic!("expected a refusal"),
        }
    }

    #[test]
    fn a_valid_file_of_this_process_connects() {
        let home = home_with(0o600, |_| {});
        let connection = run(&home, &SystemProcesses, Some(own_uid()));
        let Connection::Ok { url, pid, .. } = &connection else {
            panic!("expected ok, got {connection:?}");
        };
        assert_eq!(url, "http://127.0.0.1:4711");
        assert_eq!(*pid, std::process::id());
    }

    #[test]
    fn the_token_is_redacted_in_debug_but_serialized_for_the_webview() {
        let home = home_with(0o600, |_| {});
        let connection = run(&home, &SystemProcesses, Some(own_uid()));
        assert!(!format!("{connection:?}").contains(TOKEN));
        assert!(format!("{connection:?}").contains("[redacted]"));
        assert!(serde_json::to_string(&connection).unwrap().contains(TOKEN));
    }

    #[test]
    fn refusals_of_the_file_carry_a_reason_and_never_the_token() {
        let mine = Some(own_uid());
        let cases: Vec<(&str, TempHome, Option<u32>, Reason)> = vec![
            ("mode", home_with(0o644, |_| {}), mine, Reason::UnsafeFile),
            (
                "owner",
                home_with(0o600, |_| {}),
                mine.map(|uid| uid + 1),
                Reason::UnsafeFile,
            ),
            (
                "oversized",
                home_with(0o600, |b| b["padding"] = "x".repeat(5000).into()),
                mine,
                Reason::TooLarge,
            ),
            (
                "schema",
                home_with(0o600, |b| b["schema"] = "other/v9".into()),
                mine,
                Reason::BadSchema,
            ),
            (
                "url host",
                home_with(0o600, |b| b["url"] = "http://10.0.0.1:4711".into()),
                mine,
                Reason::BadUrl,
            ),
            (
                "url port",
                home_with(0o600, |b| b["url"] = "http://127.0.0.1:0".into()),
                mine,
                Reason::BadUrl,
            ),
            (
                "url path",
                home_with(0o600, |b| b["url"] = "http://127.0.0.1:80/x".into()),
                mine,
                Reason::BadUrl,
            ),
            (
                "token",
                home_with(0o600, |b| b["token"] = "abc".into()),
                mine,
                Reason::BadToken,
            ),
            (
                "uppercase token",
                home_with(0o600, |b| b["token"] = TOKEN.to_uppercase().into()),
                mine,
                Reason::BadToken,
            ),
        ];
        for (name, home, owner, expected) in cases {
            let connection = run(&home, &SystemProcesses, owner);
            assert_eq!(refusal(&connection), expected, "{name}");
            assert!(!format!("{connection:?}").contains(TOKEN), "{name}");
        }
    }

    #[test]
    fn a_missing_file_is_missing() {
        let home = TempHome::new();
        assert_eq!(
            refusal(&run(&home, &SystemProcesses, None)),
            Reason::MissingFile
        );
    }

    #[test]
    fn a_symlink_is_refused() {
        let home = home_with(0o600, |_| {});
        let file = home.path().join(".fogon/fogond.json");
        let target = home.path().join("real.json");
        std::fs::rename(&file, &target).unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        assert_eq!(
            refusal(&run(&home, &SystemProcesses, Some(own_uid()))),
            Reason::UnsafeFile
        );
    }

    #[test]
    fn a_stale_file_is_refused_for_each_process_mismatch() {
        let home = home_with(0o600, |_| {});
        let facts = SystemProcesses::facts(std::process::id()).unwrap();
        let uid = Some(own_uid());
        let owner = Some(own_uid());
        let wrong_name = Policy {
            home: home.path(),
            processes: &SystemProcesses,
            exe_name: "fogond",
            owner,
        };
        let stale = [
            ("dead pid", Fake { facts: None, uid }),
            (
                "another owner",
                Fake {
                    facts: Some(ProcessFacts {
                        uid: uid.map(|u| u + 1),
                        ..facts.clone()
                    }),
                    uid,
                },
            ),
            (
                "another executable",
                Fake {
                    facts: Some(ProcessFacts {
                        exe: Some(PathBuf::from("/bin/sh")),
                        ..facts.clone()
                    }),
                    uid,
                },
            ),
            (
                "started after the file",
                Fake {
                    facts: Some(ProcessFacts {
                        started: facts.started + 60,
                        ..facts.clone()
                    }),
                    uid,
                },
            ),
        ];
        for (name, fake) in stale {
            let connection = run(&home, &fake, owner);
            assert_eq!(refusal(&connection), Reason::StaleConnectionFile, "{name}");
        }
        // The executable is not named `fogond`.
        assert_eq!(refusal(&check(&wrong_name)), Reason::StaleConnectionFile);
    }

    #[test]
    fn rfc3339_parses_to_epoch_seconds() {
        assert_eq!(parse_rfc3339("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_rfc3339("2026-12-09T12:00:00Z"), Some(1_796_817_600));
        assert_eq!(
            parse_rfc3339("2026-12-09T12:00:00.250Z"),
            Some(1_796_817_600)
        );
        assert_eq!(parse_rfc3339("not a time"), None);
        assert_eq!(parse_rfc3339("2026-13-09T12:00:00Z"), None);
    }
}
