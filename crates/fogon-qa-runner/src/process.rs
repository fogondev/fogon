use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use fogon_core::qa::application::{Emulator, InputLine, ProcessRunner, StepSpec};
use fogon_core::qa::domain::{EVIDENCE_CAP, ExitKind, StepOutcome};

use crate::sweep::record_emulator;

/// The system `kill`: signals go to a whole process group, by absolute path.
const KILL: &str = "/bin/kill";
/// The system `script`, which runs a command under a pseudo-terminal.
const SCRIPT: &str = "/usr/bin/script";
/// How long a prompt gets to switch off the echo before the answer is typed.
const PROMPT_SETTLE: Duration = Duration::from_millis(150);
/// How long an emulator has to print its first line.
const EMULATOR_START: Duration = Duration::from_secs(10);
/// How long a step has to leave after SIGTERM before SIGKILL.
const TERM_GRACE: Duration = Duration::from_secs(2);

/// Runs steps and emulators, each in its own process group.
#[derive(Debug, Clone, Copy, Default)]
pub struct StdProcessRunner;

/// Sends `signal` (`TERM`, `KILL`) to the process group `pgid`.
fn signal_group(signal: &str, pgid: u32) -> bool {
    Command::new(KILL)
        .arg(format!("-{signal}"))
        .arg("--")
        .arg(format!("-{pgid}"))
        .env_clear()
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// The bytes of a stream read so far, and the thread reading it.
struct Capture {
    bytes: Arc<Mutex<Vec<u8>>>,
    handle: JoinHandle<()>,
}

/// Keeps the first `EVIDENCE_CAP + 1` bytes of a stream and drains the rest.
fn capture(mut stream: impl Read + Send + 'static) -> Capture {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&bytes);
    let handle = thread::spawn(move || {
        let mut chunk = [0_u8; 8192];
        while let Ok(n) = stream.read(&mut chunk) {
            if n == 0 {
                break;
            }
            if let Ok(mut kept) = kept.lock() {
                let room = (EVIDENCE_CAP + 1).saturating_sub(kept.len());
                kept.extend_from_slice(&chunk[..n.min(room)]);
            }
        }
    });
    Capture { bytes, handle }
}

impl ProcessRunner for StdProcessRunner {
    fn start_multica(
        &self,
        program: &Path,
        seed: &Path,
        run_dir: &Path,
    ) -> Result<Box<dyn Emulator>, String> {
        let token = read_token(seed)?;
        // No `process_group`: it stays in the runner's group, so a Ctrl-C in a terminal reaches it.
        let mut child = Command::new(program)
            .arg("--seed")
            .arg(seed)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("the Multica emulator could not start: {}", e.kind()))?;
        let command = format!("{} --seed {}", program.display(), seed.display());
        let recorded = record_emulator(run_dir, child.id(), &command);
        let stdout = child.stdout.take();
        let (sender, receiver) = mpsc::channel();
        // Keeps reading after the first line so the emulator never writes to a closed pipe.
        thread::spawn(move || {
            let Some(stdout) = stdout else { return };
            let mut lines = BufReader::new(stdout).lines();
            if let Some(Ok(first)) = lines.next() {
                let _ = sender.send(first);
            }
            for _ in lines {}
        });
        let mut emulator = StdEmulator {
            child,
            url: String::new(),
            token,
        };
        recorded.map_err(|e| format!("the emulator's pid file: {}", e.kind()))?;
        let first = receiver
            .recv_timeout(EMULATOR_START)
            .map_err(|_| "the Multica emulator did not start within 10 s".to_owned())?;
        emulator.url = loopback_url(&first)?;
        Ok(Box::new(emulator))
    }

    fn run(&self, step: &StepSpec) -> StepOutcome {
        let started = Instant::now();
        let elapsed = |s: Instant| u64::try_from(s.elapsed().as_millis()).unwrap_or(u64::MAX);
        let failed = |reason: String| StepOutcome {
            exit: ExitKind::Code(-1),
            stdout: String::new(),
            stderr: reason,
            duration_ms: 0,
        };
        if step.tty && !Path::new(SCRIPT).exists() {
            return failed("pseudo-terminal needs the system script command".to_owned());
        }
        let spawned = command_for(step)
            .current_dir(&step.cwd)
            .env_clear()
            .envs(step.env.iter().map(|(k, v)| (k, v)))
            .envs((step.tty && !cfg!(target_os = "macos")).then_some(("SHELL", "/bin/sh")))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(e) => return failed(format!("could not start the program: {}", e.kind())),
        };
        let pgid = child.id();
        let out = child.stdout.take().map(capture);
        let err = child.stderr.take().map(capture);
        let mut driver = Driver {
            stdin: child.stdin.take(),
            pending: step.input.iter().cloned().collect(),
            seen_up_to: 0,
            matched_at: None,
            output: out.as_ref().map(|c| Arc::clone(&c.bytes)),
            interrupt_after: step.interrupt_after,
            interrupted: false,
            tty: step.tty,
            pgid,
        };
        let exit = wait_with_timeout(&mut child, pgid, step.timeout, &mut driver);
        // Whatever the step left behind in its group goes with it.
        signal_group("KILL", pgid);
        drop(driver);
        let join = |c: Option<Capture>| {
            let Some(c) = c else { return String::new() };
            let _ = c.handle.join();
            let Ok(bytes) = c.bytes.lock() else {
                return String::new();
            };
            let text = String::from_utf8_lossy(&bytes).into_owned();
            // A terminal transcript has CR LF line ends.
            if step.tty {
                text.replace('\r', "")
            } else {
                text
            }
        };
        StepOutcome {
            exit,
            stdout: join(out),
            stderr: join(err),
            duration_ms: elapsed(started),
        }
    }
}

/// The command to spawn for a step: the program itself, or `script` around it for a terminal.
fn command_for(step: &StepSpec) -> Command {
    if !step.tty {
        let mut command = Command::new(&step.program);
        command.args(&step.args);
        return command;
    }
    let mut command = Command::new(SCRIPT);
    if cfg!(target_os = "macos") {
        // `script` execs the command without a shell.
        command
            .args(["-q", "/dev/null"])
            .arg(&step.program)
            .args(&step.args);
    } else {
        // util-linux `script -c` goes through a shell: every word is one quoted word.
        let words = std::iter::once(step.program.to_string_lossy().into_owned())
            .chain(step.args.iter().cloned())
            .map(|word| shell_quote(&word))
            .collect::<Vec<_>>()
            .join(" ");
        command.args(["-q", "-e", "-c", &words, "/dev/null"]);
    }
    command
}

/// One POSIX single-quoted word.
fn shell_quote(word: &str) -> String {
    format!("'{}'", word.replace('\'', "'\\''"))
}

/// Writes a step's input lines and interrupts it, while it runs.
struct Driver {
    stdin: Option<ChildStdin>,
    pending: VecDeque<InputLine>,
    /// How much of the output earlier `wait_for` texts have used up.
    seen_up_to: usize,
    /// When the current `wait_for` text showed up.
    matched_at: Option<Instant>,
    output: Option<Arc<Mutex<Vec<u8>>>>,
    interrupt_after: Option<Duration>,
    interrupted: bool,
    tty: bool,
    pgid: u32,
}

impl Driver {
    fn write(&mut self, bytes: &[u8]) {
        if let Some(stdin) = self.stdin.as_mut() {
            let _ = stdin.write_all(bytes).and_then(|()| stdin.flush());
        }
    }

    /// Where `text` first shows in the output after the part already used, as the end offset.
    fn found(&self, text: &str) -> Option<usize> {
        let output = self.output.as_ref()?.lock().ok()?;
        let rest = output.get(self.seen_up_to..)?;
        let needle = text.as_bytes();
        let at = rest
            .windows(needle.len().max(1))
            .position(|w| w == needle)?;
        Some(self.seen_up_to + at + needle.len())
    }

    fn poll(&mut self, elapsed: Duration) {
        while let Some(next) = self.pending.front() {
            if let Some(text) = next.wait_for.clone() {
                let Some(end) = self.found(&text) else { break };
                let seen = *self.matched_at.get_or_insert_with(Instant::now);
                // A prompt that turns the echo off does it just after it is printed.
                if seen.elapsed() < PROMPT_SETTLE {
                    break;
                }
                self.seen_up_to = end;
                self.matched_at = None;
            }
            let Some(next) = self.pending.pop_front() else {
                break;
            };
            self.write(format!("{}\n", next.line).as_bytes());
        }
        if !self.interrupted && self.interrupt_after.is_some_and(|after| elapsed >= after) {
            self.interrupted = true;
            if self.tty {
                // Ctrl-C typed in the terminal: the line discipline signals the foreground group.
                self.write(&[0x03]);
            } else {
                signal_group("INT", self.pgid);
            }
        }
    }
}

fn wait_with_timeout(
    child: &mut Child,
    pgid: u32,
    timeout: Duration,
    driver: &mut Driver,
) -> ExitKind {
    let started = Instant::now();
    loop {
        if let Ok(Some(status)) = child.try_wait() {
            return status
                .code()
                .map(ExitKind::Code)
                .or_else(|| status.signal().map(ExitKind::Signal))
                .unwrap_or(ExitKind::Code(-1));
        }
        if started.elapsed() >= timeout {
            break;
        }
        driver.poll(started.elapsed());
        thread::sleep(Duration::from_millis(10));
    }
    if !signal_group("TERM", pgid) {
        let _ = child.kill();
    }
    let grace = Instant::now();
    while grace.elapsed() < TERM_GRACE {
        if matches!(child.try_wait(), Ok(Some(_))) {
            return ExitKind::Timeout;
        }
        thread::sleep(Duration::from_millis(10));
    }
    signal_group("KILL", pgid);
    let _ = child.kill();
    let _ = child.wait();
    ExitKind::Timeout
}

struct StdEmulator {
    child: Child,
    url: String,
    token: String,
}

impl Emulator for StdEmulator {
    fn url(&self) -> &str {
        &self.url
    }

    fn token(&self) -> &str {
        &self.token
    }
}

impl Drop for StdEmulator {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// `listening on http://127.0.0.1:<port>` and nothing else.
fn loopback_url(line: &str) -> Result<String, String> {
    let url = line
        .strip_prefix("listening on ")
        .and_then(|url| url.strip_prefix("http://127.0.0.1:"))
        .filter(|port| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()))
        .map(|port| format!("http://127.0.0.1:{port}"));
    url.ok_or_else(|| "the Multica emulator did not report a loopback address".to_owned())
}

fn read_token(seed: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(seed).map_err(|e| format!("seed: {}", e.kind()))?;
    let json: serde_json::Value =
        serde_json::from_str(&text).map_err(|_| "the seed is not JSON".to_owned())?;
    json["token"]
        .as_str()
        .map(str::to_owned)
        .ok_or_else(|| "the seed has no token".to_owned())
}

#[cfg(test)]
mod tests {
    use super::loopback_url;

    #[test]
    fn only_a_loopback_address_is_accepted() {
        assert_eq!(
            loopback_url("listening on http://127.0.0.1:4040").as_deref(),
            Ok("http://127.0.0.1:4040")
        );
        for bad in [
            "listening on http://0.0.0.0:4040",
            "listening on http://127.0.0.1:",
            "listening on http://127.0.0.1:40x0",
            "listening on http://127.0.0.1.evil.com:80",
            "hello",
        ] {
            assert!(loopback_url(bad).is_err(), "{bad}");
        }
    }
}
