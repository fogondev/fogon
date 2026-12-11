//! The pieces the orchestrator and runtime tests share: a `fogon` command with its own `HOME` and
//! test keychain, and an orchestrator process on an ephemeral loopback port.
#![allow(
    dead_code,
    unreachable_pub,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::assigning_clones
)] // test code may panic

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

/// A machine: an empty `HOME` and a directory that stands for the keychain.
pub struct Machine {
    pub home: tempfile::TempDir,
    pub keychain: tempfile::TempDir,
}

impl Machine {
    pub fn new() -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
        }
    }

    /// `fogon` with this machine's environment.
    pub fn command(&self) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.home.path())
            .env("FOGON_TEST_CREDENTIAL_STORE", self.keychain.path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    /// Runs `fogon <args>` with `stdin` and waits.
    pub fn run(&self, args: &[&str], stdin: &str) -> Output {
        let mut child = self
            .command()
            .args(args)
            .stdin(Stdio::piped())
            .spawn()
            .expect("fogon starts");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        child.wait_with_output().unwrap()
    }

    /// Every file of the test keychain with its contents.
    pub fn keychain_entries(&self) -> Vec<String> {
        std::fs::read_dir(self.keychain.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("entry-"))
            .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
            .collect()
    }

    /// Puts `secret` in the keychain under `account`, as the keychain adapter would.
    pub fn keychain_put(&self, account: &str, secret: &str) {
        use std::fmt::Write as _;
        let name = account.bytes().fold(String::new(), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        });
        std::fs::write(self.keychain.path().join(format!("entry-{name}")), secret).unwrap();
    }
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// A running `fogon orchestrator serve`.
pub struct Server {
    pub child: Child,
    pub url: String,
    /// The admin token `--init-token` printed.
    pub admin: String,
    pub state: PathBuf,
    lines: Receiver<String>,
    seen: Vec<String>,
}

impl Server {
    /// Starts the server on `127.0.0.1:0` over a state database in `dir`. `extra` is added to the
    /// process environment (the time scale of the process tests, say).
    pub fn start(machine: &Machine, dir: &Path, extra: &[(&str, &str)]) -> Self {
        let state = dir.join("state.db");
        let mut command = machine.command();
        command
            .args([
                "orchestrator",
                "serve",
                "--bind",
                "127.0.0.1:0",
                "--init-token",
            ])
            .arg("--state")
            .arg(&state)
            .envs(extra.iter().copied());
        let mut child = command.spawn().expect("the orchestrator starts");
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut admin = String::new();
        stdout.read_line(&mut admin).expect("the admin token line");
        let (tx, lines) = channel();
        let stderr = child.stderr.take().unwrap();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                let _ = tx.send(line);
            }
        });
        let mut server = Self {
            child,
            url: String::new(),
            admin: admin.trim().to_owned(),
            state,
            lines,
            seen: Vec::new(),
        };
        let line = server.wait_for("listening on ");
        server.url = line
            .split("listening on ")
            .nth(1)
            .unwrap()
            .trim()
            .to_owned();
        server
    }

    /// Waits for a stderr line that contains `needle`.
    pub fn wait_for(&mut self, needle: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            if let Ok(line) = self.lines.recv_timeout(Duration::from_millis(100)) {
                self.seen.push(line.clone());
                if line.contains(needle) {
                    return line;
                }
            }
        }
        panic!("the server never said {needle:?}; it said {:?}", self.seen);
    }

    pub fn pid(&self) -> u32 {
        self.child.id()
    }

    /// Sends a signal by name (`TERM`, `INT`).
    pub fn signal(&self, name: &str) {
        signal(self.pid(), name);
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn signal(pid: u32, name: &str) {
    let status = Command::new("kill")
        .arg(format!("-{name}"))
        .arg(pid.to_string())
        .status()
        .expect("kill runs");
    assert!(status.success());
}

/// Waits for a child to exit and returns its code.
pub fn exit_code(child: &mut Child, within: Duration) -> Option<i32> {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            return status.code();
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    None
}
