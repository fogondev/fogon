//! Running `gh api`: a clean environment, a kill timeout and capped output.

use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

/// Most bytes of a response.
const MAX_RESPONSE: usize = 8 * 1024 * 1024;
/// Most bytes of a job log kept.
const MAX_LOG: usize = 4 * 1024 * 1024;
/// Most bytes of `gh`'s stderr read to look for a 404 (never copied anywhere).
const MAX_STDERR: usize = 64 * 1024;
/// How long one call may run.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Why a call gave no body.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Call {
    /// GitHub answered 404.
    NotFound,
    /// Anything else: a failure, the timeout, an oversized or unreadable answer.
    Failed,
}

/// The `gh` executable.
#[derive(Debug, Clone)]
pub(crate) struct Gh {
    path: PathBuf,
    pub(crate) timeout: Duration,
}

impl Gh {
    /// `None` unless `path` is absolute and an executable file.
    pub(crate) fn new(path: PathBuf) -> Option<Self> {
        let meta = std::fs::metadata(&path).ok()?;
        let usable = path.is_absolute() && meta.is_file() && meta.permissions().mode() & 0o111 != 0;
        usable.then_some(Self {
            path,
            timeout: TIMEOUT,
        })
    }

    /// `gh api --method GET <path>`.
    pub(crate) fn get(&self, path: &str) -> Result<Vec<u8>, Call> {
        self.fetch(path, MAX_RESPONSE, false)
    }

    /// The same, for a log: the first 4 MiB are kept and the rest is dropped.
    /// Actions logs are coloured, and `gh` refuses to print escape sequences unless asked: the
    /// log is asked with `--allow-escape-sequences` and its sequences are taken out.
    pub(crate) fn get_log(&self, path: &str) -> Result<Vec<u8>, Call> {
        self.fetch(path, MAX_LOG, true)
            .map(|body| without_escapes(&body))
    }

    fn fetch(&self, path: &str, cap: usize, keep_cut: bool) -> Result<Vec<u8>, Call> {
        let mut command = Command::new(&self.path);
        command
            .args(["api", "--method", "GET", path])
            .args(keep_cut.then_some("--allow-escape-sequences"))
            .env_clear()
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        for name in ["HOME", "PATH"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        let mut child = command.spawn().map_err(|_| Call::Failed)?;
        let stdout = child.stdout.take().ok_or(Call::Failed)?;
        let stderr = child.stderr.take().ok_or(Call::Failed)?;
        let out = thread::spawn(move || read_capped(stdout, cap));
        let err = thread::spawn(move || read_capped(stderr, MAX_STDERR));
        let started = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(status)) => break Some(status),
                Ok(None) if started.elapsed() < self.timeout => {
                    thread::sleep(Duration::from_millis(5));
                }
                // Over time, or the wait itself failed: the process is killed either way.
                _ => {
                    kill_group(&mut child);
                    break None;
                }
            }
        };
        let (body, too_big) = out.join().map_err(|_| Call::Failed)?;
        let (stderr, _) = err.join().map_err(|_| Call::Failed)?;
        match status {
            // A cut log is closed early, so `gh` may exit with an error: the part read is kept.
            _ if keep_cut && too_big && status.is_some() => Ok(body),
            Some(status) if status.success() && !too_big => Ok(body),
            Some(status) if !status.success() && has_404(&stderr) => Err(Call::NotFound),
            _ => Err(Call::Failed),
        }
    }
}

/// Kills `child` with its whole process group (on macOS `gh`'s keyring helper may outlive it), or
/// the child alone when the group kill fails, and reaps it.
fn kill_group(child: &mut Child) {
    let killed = Command::new("/bin/kill")
        .args(["-KILL", &format!("-{}", child.id())])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success());
    if !killed {
        let _ = child.kill();
    }
    let _ = child.wait();
}

/// Reads up to `cap` bytes; the flag says there was more (the rest is dropped by closing the pipe).
fn read_capped(mut pipe: impl Read, cap: usize) -> (Vec<u8>, bool) {
    let mut body = Vec::new();
    let mut limited = (&mut pipe).take(cap as u64 + 1);
    if limited.read_to_end(&mut body).is_err() {
        return (Vec::new(), true);
    }
    let over = body.len() > cap;
    body.truncate(cap);
    (body, over)
}

fn has_404(stderr: &[u8]) -> bool {
    String::from_utf8_lossy(stderr).contains("HTTP 404")
}

/// The text without its terminal escape sequences: CSI (`ESC [ ... final`), OSC (`ESC ] ... BEL`
/// or `ESC \\`) and any other two-byte `ESC x`.
fn without_escapes(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut i = 0;
    while i < body.len() {
        if body[i] != 0x1b {
            out.push(body[i]);
            i += 1;
            continue;
        }
        match body.get(i + 1) {
            Some(b'[') => {
                i += 2;
                while i < body.len() && !(0x40..=0x7e).contains(&body[i]) {
                    i += 1;
                }
                i += 1;
            }
            Some(b']') => {
                i += 2;
                while i < body.len()
                    && body[i] != 0x07
                    && !(body[i] == 0x1b && body.get(i + 1) == Some(&b'\\'))
                {
                    i += 1;
                }
                i += if body.get(i) == Some(&0x07) { 1 } else { 2 };
            }
            _ => i += 2,
        }
    }
    out
}

#[cfg(test)]
mod escape_tests {
    use super::without_escapes;

    #[test]
    fn escape_sequences_are_taken_out_and_the_text_kept() {
        let cases: [(&[u8], &[u8]); 5] = [
            (b"\x1b[32;1mPASS\x1b[0m x", b"PASS x"),
            (b"plain [ 1s] text", b"plain [ 1s] text"),
            (b"\x1b]0;title\x07after", b"after"),
            (b"\x1b]8;;http://x\x1b\\link\x1b]8;;\x1b\\", b"link"),
            (b"cut \x1b[3", b"cut "),
        ];
        for (input, expected) in cases {
            assert_eq!(without_escapes(input), expected, "{input:?}");
        }
    }
}
