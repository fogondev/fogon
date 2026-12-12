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

    /// `gh pr merge <url> --merge --match-head-commit <sha>`: a merge commit only when the head
    /// is still `sha`. Never `--admin`, never `--auto`, never a branch deletion: GitHub's rules
    /// decide. The caller built `url` and `sha` from validated parts.
    pub(crate) fn merge(&self, url: &str, sha: &str) -> Result<(), Call> {
        let args = ["pr", "merge", url, "--merge", "--match-head-commit", sha];
        self.run(&args, MAX_RESPONSE, false).map(drop)
    }

    fn fetch(&self, path: &str, cap: usize, keep_cut: bool) -> Result<Vec<u8>, Call> {
        let args = ["api", "--method", "GET", path];
        let more = keep_cut.then_some("--allow-escape-sequences");
        let all: Vec<&str> = args.into_iter().chain(more).collect();
        self.run(&all, cap, keep_cut)
    }

    /// A conditional read of the events of a repository for the poll of a local orchestrator
    /// (S13, D159): `gh api --method GET -i [-H 'If-None-Match: <etag>'] <path>`. The answer is the
    /// status line and headers, a blank line and the body; a `304` (the etag still holds) is
    /// [`Polled::NotModified`], whether `gh` exits with an error for it or not.
    pub(crate) fn get_conditional(&self, path: &str, etag: Option<&str>) -> Result<Polled, Call> {
        let header = etag.map(|etag| format!("If-None-Match: {etag}"));
        let mut args = vec!["api", "--method", "GET", "-i"];
        if let Some(header) = &header {
            args.extend(["-H", header]);
        }
        args.push(path);
        let raw = self.run_raw(&args, MAX_RESPONSE)?;
        let status = http_status(&raw.body);
        if status == Some(304) || (!raw.success && has_status(&raw.stderr, 304)) {
            return Ok(Polled::NotModified);
        }
        if !raw.exited || raw.too_big {
            return Err(Call::Failed);
        }
        match status {
            Some(200) if raw.success => split_response(&raw.body)
                .map(|(head, body)| Polled::Fresh {
                    etag: header_value(head, "etag"),
                    body: body.to_vec(),
                })
                .ok_or(Call::Failed),
            _ if !raw.success && has_404(&raw.stderr) => Err(Call::NotFound),
            _ => Err(Call::Failed),
        }
    }

    fn run(&self, args: &[&str], cap: usize, keep_cut: bool) -> Result<Vec<u8>, Call> {
        let raw = self.run_raw(args, cap)?;
        match raw {
            // A cut log is closed early, so `gh` may exit with an error: the part read is kept.
            Raw {
                exited: true,
                too_big: true,
                ..
            } if keep_cut => Ok(raw.body),
            Raw {
                exited: true,
                success: true,
                too_big: false,
                ..
            } => Ok(raw.body),
            Raw {
                exited: true,
                success: false,
                ..
            } if has_404(&raw.stderr) => Err(Call::NotFound),
            _ => Err(Call::Failed),
        }
    }

    fn run_raw(&self, args: &[&str], cap: usize) -> Result<Raw, Call> {
        let mut command = Command::new(&self.path);
        command
            .args(args)
            .env_clear()
            .env("GH_PROMPT_DISABLED", "1")
            .env("NO_COLOR", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        command.envs(kept_env(|name| std::env::var_os(name)));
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
        Ok(Raw {
            exited: status.is_some(),
            success: status.is_some_and(|status| status.success()),
            body,
            stderr,
            too_big,
        })
    }
}

/// What `gh` printed and how it ended.
struct Raw {
    /// It exited by itself (it was not killed at the deadline).
    exited: bool,
    /// It exited with code 0.
    success: bool,
    body: Vec<u8>,
    stderr: Vec<u8>,
    too_big: bool,
}

/// What a conditional read found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Polled {
    /// `304`: nothing changed since the etag.
    NotModified,
    /// `200`: the body, and the etag to ask with next time.
    Fresh { etag: Option<String>, body: Vec<u8> },
}

/// The status code of the first line of a `gh api -i` answer (`HTTP/2.0 304 Not Modified`).
fn http_status(output: &[u8]) -> Option<u16> {
    let line = output.split(|b| *b == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let rest = line.strip_prefix("HTTP/")?;
    rest.split_whitespace().nth(1)?.parse().ok()
}

/// `HTTP 304` in `gh`'s error line, as it prints it for a status it treats as a failure.
fn has_status(stderr: &[u8], code: u16) -> bool {
    String::from_utf8_lossy(stderr).contains(&format!("HTTP {code}"))
}

/// The head (status line and headers) and the body of an answer printed with `-i`.
fn split_response(output: &[u8]) -> Option<(&[u8], &[u8])> {
    let crlf = output
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|i| (i, 4));
    let lf = output.windows(2).position(|w| w == b"\n\n").map(|i| (i, 2));
    let (at, width) = match (crlf, lf) {
        (Some(a), Some(b)) => {
            if a.0 <= b.0 {
                a
            } else {
                b
            }
        }
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => return None,
    };
    Some((&output[..at], &output[at + width..]))
}

/// The value of a header of `head`, by name without regard to case; only a printable ASCII one.
fn header_value(head: &[u8], name: &str) -> Option<String> {
    let text = std::str::from_utf8(head).ok()?;
    text.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        let value = value.trim();
        (key.trim().eq_ignore_ascii_case(name)
            && (1..=200).contains(&value.len())
            && value.bytes().all(|b| b.is_ascii_graphic() || b == b' '))
        .then(|| value.to_owned())
    })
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

/// The variables `gh` keeps from the caller: `HOME`, `PATH`, and for a sandbox microVM (D82) its
/// token and the proxy that puts the real token in. Nothing that could send `gh` elsewhere or
/// give it other credentials (`GH_HOST`, `GH_CONFIG_DIR`, `GITHUB_TOKEN`, ...) ever passes.
const KEPT_ENV: [&str; 9] = [
    "HOME",
    "PATH",
    "GH_TOKEN",
    "HTTPS_PROXY",
    "https_proxy",
    "HTTP_PROXY",
    "http_proxy",
    "NO_PROXY",
    "no_proxy",
];

fn kept_env(
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<(&'static str, std::ffi::OsString)> {
    KEPT_ENV
        .iter()
        .filter_map(|name| lookup(name).map(|value| (*name, value)))
        .collect()
}

#[cfg(test)]
mod env_tests {
    use super::kept_env;

    #[test]
    fn gh_keeps_its_token_and_the_proxy_and_nothing_else() {
        let caller = [
            ("HOME", "/home/agent"),
            ("PATH", "/usr/bin"),
            ("GH_TOKEN", "gho_sentinel"),
            ("HTTPS_PROXY", "http://proxy:3128"),
            ("https_proxy", "http://proxy:3128"),
            ("NO_PROXY", "localhost"),
            ("GH_HOST", "evil.example"),
            ("GH_CONFIG_DIR", "/tmp/x"),
            ("GITHUB_TOKEN", "x"),
            ("GH_ENTERPRISE_TOKEN", "x"),
            ("FOGON_RUN_SECRET", "x"),
            ("SSL_CERT_FILE", "/tmp/ca.pem"),
        ];
        let lookup = |name: &str| {
            caller
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, v)| std::ffi::OsString::from(v))
        };
        let names: Vec<&str> = kept_env(lookup).into_iter().map(|(n, _)| n).collect();
        assert_eq!(
            names,
            [
                "HOME",
                "PATH",
                "GH_TOKEN",
                "HTTPS_PROXY",
                "https_proxy",
                "NO_PROXY"
            ]
        );
    }
}
