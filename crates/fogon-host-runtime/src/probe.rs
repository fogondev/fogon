//! Running one child process with bounds: no shell, null stdin and stderr, a deadline, capped
//! stdout (spec decision 6, "Bounds").

use std::ffi::OsString;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::answer::Exit;

/// Most bytes read from the child's stdout; the rest is drained and dropped.
const MAX_OUTPUT: u64 = 64 * 1024;
/// How often the deadline is checked while the child runs.
const POLL: Duration = Duration::from_millis(5);
/// The variable that tells Claude Code where its config lives.
const CONFIG_DIR_VAR: &str = "CLAUDE_CONFIG_DIR";

/// The environment a child gets.
pub(crate) enum ChildEnv {
    /// The process environment, without Fogón's own variables (`MULTICA_*`, `FOGON_*`), plus
    /// the given one.
    Inherited { config_dir: Option<PathBuf> },
    /// Exactly `HOME` (when set), `PATH` and `CLAUDE_CONFIG_DIR`.
    Cleared {
        home: Option<OsString>,
        path: OsString,
        config_dir: PathBuf,
    },
}

/// What a finished child left.
pub(crate) struct Finished {
    pub(crate) exit: Exit,
    pub(crate) stdout: Vec<u8>,
}

/// Why there is no output to read.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The program could not be started.
    Spawn(io::ErrorKind),
    /// The deadline passed; the child was killed and reaped.
    TimedOut,
}

fn build(program: &Path, args: &[&str], env: &ChildEnv) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    match env {
        ChildEnv::Inherited { config_dir } => {
            // Fogón's own credentials (the Multica token, whatever name `factory.yaml` gave
            // it) are not the provider's business.
            for (name, _) in std::env::vars_os() {
                let name = name.to_string_lossy();
                if name.starts_with("MULTICA_") || name.starts_with("FOGON_") {
                    command.env_remove(&*name);
                }
            }
            if let Some(dir) = config_dir {
                command.env(CONFIG_DIR_VAR, dir);
            }
        }
        ChildEnv::Cleared {
            home,
            path,
            config_dir,
        } => {
            command
                .env_clear()
                .env("PATH", path)
                .env(CONFIG_DIR_VAR, config_dir);
            if let Some(home) = home {
                command.env("HOME", home);
            }
        }
    }
    command
}

/// Runs `program args` and waits at most `timeout` for it and for its stdout to close. A child
/// that outlives the deadline is killed and reaped; the reader thread is never joined past the
/// deadline, so a grandchild holding the pipe cannot block the caller.
pub(crate) fn run(
    program: &Path,
    args: &[&str],
    env: &ChildEnv,
    timeout: Duration,
) -> Result<Finished, Failure> {
    let deadline = Instant::now() + timeout;
    let mut child = build(program, args, env)
        .spawn()
        .map_err(|error| Failure::Spawn(error.kind()))?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err(Failure::Spawn(io::ErrorKind::BrokenPipe));
    };
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let _ = (&mut stdout).take(MAX_OUTPUT).read_to_end(&mut kept);
        let _ = io::copy(&mut stdout, &mut io::sink());
        let _ = sender.send(kept);
    });
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(POLL),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Failure::TimedOut);
            }
        }
    };
    let left = deadline.saturating_duration_since(Instant::now());
    let stdout = receiver.recv_timeout(left).map_err(|_| Failure::TimedOut)?;
    let exit = status.code().map_or(Exit::Signal, Exit::Code);
    Ok(Finished { exit, stdout })
}
