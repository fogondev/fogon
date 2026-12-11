//! The repository the runner builds: its own clone, fetched by SHA with a hardened git
//! (behavior 11). No hook, `insteadOf`, `http.proxy` from git config or credential helper of the
//! caller's applies; only the environment proxy variables pass, because the agent sandbox reaches
//! the network through them.

use std::fs::{self, DirBuilder};
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::qa::application::{CloneState, Source, SourceClone};

use crate::sweep::{CLONE_PREFIX, sweep_clones, write_owner};

/// The system git: never looked up through a `PATH`.
const GIT: &str = "/usr/bin/git";
/// The only `PATH` git gets.
const PATH: &str = "/usr/bin:/bin";
/// The only variables git inherits besides the fixed ones: the agent sandbox reaches the network
/// only through its proxy, so without them git cannot reach GitHub from an agent's turn.
const PROXY_VARS: [&str; 8] = [
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
];

/// The proxy settings of `vars` that git keeps, in [`PROXY_VARS`] order.
fn proxy_env(vars: impl IntoIterator<Item = (String, String)>) -> Vec<(String, String)> {
    let mut kept: Vec<(String, String)> = vars
        .into_iter()
        .filter(|(key, _)| PROXY_VARS.contains(&key.as_str()))
        .collect();
    kept.sort_by_key(|(key, _)| PROXY_VARS.iter().position(|name| name == key));
    kept
}
/// Looks up the home repository URL of a project.
type HomeLookup = Box<dyn Fn(&str) -> Result<String, String>>;

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// A private directory `<tmp>/fogon-qa-clone-…/` holding the clone (`repo/`) and the `HOME` git
/// sees (`home/`). Removed when dropped; a runner that dies leaves an owner record for the next
/// run's sweep.
struct Scratch {
    root: PathBuf,
    repo: PathBuf,
    home: PathBuf,
}

impl Scratch {
    fn create(tmp: &Path) -> Result<Self, String> {
        for _ in 0..16 {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |d| d.subsec_nanos());
            let name = format!(
                "{CLONE_PREFIX}{}-{nanos}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            );
            let root = tmp.join(name);
            match DirBuilder::new().mode(0o700).create(&root) {
                Ok(()) => {
                    let scratch = Self {
                        repo: root.join("repo"),
                        home: root.join("home"),
                        root,
                    };
                    write_owner(&scratch.root).map_err(|e| e.kind().to_string())?;
                    for dir in [&scratch.repo, &scratch.home] {
                        DirBuilder::new()
                            .mode(0o700)
                            .create(dir)
                            .map_err(|e| e.kind().to_string())?;
                    }
                    return Ok(scratch);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("temporary directory: {}", e.kind())),
            }
        }
        Err("temporary directory: no free name".to_owned())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Runs the system git in `dir` with a cleared environment and the hardening options.
fn git(scratch: &Scratch, dir: &Path, allow_local: bool, args: &[&str]) -> Result<String, String> {
    let file_protocol = if allow_local {
        "protocol.file.allow=always"
    } else {
        "protocol.file.allow=never"
    };
    let proxies = proxy_env(std::env::vars());
    let output = Command::new(GIT)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            file_protocol,
        ])
        .args(proxy_auth(&proxies))
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", PATH)
        .env("HOME", &scratch.home)
        // macOS's /usr/bin/git is an xcrun shim that writes a cache to TMPDIR; without it, it falls
        // back to the user's /var/folders directory, which the agent sandbox does not let it write.
        .env("TMPDIR", &scratch.home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .envs(proxies.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("{GIT}: {}", e.kind()))?;
    if !output.status.success() {
        return Err(format!(
            // CISO N1: quoted, so the reader sees it as data and not as the runner's own words.
            "git {} failed: git said: \"{}\"",
            args.first().unwrap_or(&""),
            first_line(&output.stderr)
        ));
    }
    String::from_utf8(output.stdout).map_err(|_| "git printed text that is not UTF-8".to_owned())
}

/// The agent sandbox's proxy wants its credentials (in the proxy URL) on the first CONNECT; git's
/// default waits for a challenge the proxy never sends. Claude Code sets this through
/// `GIT_CONFIG_PARAMETERS`, which stays cleared, so it is set here, and only for a loopback proxy:
/// a remote proxy offering NTLM would otherwise get its password as basic auth (CISO N1).
fn proxy_auth(proxies: &[(String, String)]) -> &'static [&'static str] {
    let loopback = proxies
        .iter()
        .filter(|(key, _)| key.eq_ignore_ascii_case("https_proxy"))
        .all(|(_, url)| matches!(proxy_host(url), "127.0.0.1" | "localhost" | "[::1]"));
    let any = proxies
        .iter()
        .any(|(key, _)| key.eq_ignore_ascii_case("https_proxy"));
    if any && loopback {
        &["-c", "http.proxyAuthMethod=basic"]
    } else {
        &[]
    }
}

/// The host of a proxy URL: after the scheme and any `user:pass@`, before the port or path.
fn proxy_host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let rest = rest.split('/').next().unwrap_or(rest);
    let rest = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    if rest.starts_with('[') {
        rest.split_inclusive(']').next().unwrap_or(rest)
    } else {
        rest.split(':').next().unwrap_or(rest)
    }
}

/// The first non-empty line of git's stderr, printable ASCII only and at most 200 characters, so a
/// failure says why (a refused proxy, an unwritable directory) without passing control bytes on.
fn first_line(stderr: &[u8]) -> String {
    let text = String::from_utf8_lossy(stderr);
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("no message");
    line.chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(200)
        .collect()
}

/// The runner's [`Source`]: project URLs from a lookup (the machine's `factory.yaml`), everything
/// else with the system git.
pub struct StdSource {
    home: HomeLookup,
    tmp: PathBuf,
    allow_local: bool,
}

impl StdSource {
    /// A source whose project URLs come from `home`.
    #[must_use]
    pub fn new(home: HomeLookup) -> Self {
        Self {
            home,
            tmp: std::env::temp_dir(),
            allow_local: false,
        }
    }

    /// Lets git fetch from a local path or `file://` URL. For tests of the adapter only: the
    /// runner's URL rule in `fogon-core` refuses anything but a GitHub URL before this matters.
    #[must_use]
    pub fn allowing_local_paths(mut self) -> Self {
        self.allow_local = true;
        self
    }

    /// Clone directories are made under `tmp` instead of the system temporary directory.
    #[must_use]
    pub fn in_tmp(mut self, tmp: PathBuf) -> Self {
        self.tmp = tmp;
        self
    }
}

impl Source for StdSource {
    fn home_url(&self, project: &str) -> Result<String, String> {
        (self.home)(project)
    }

    fn tip(&self, url: &str, branch: &str) -> Result<String, String> {
        let tmp = fs::canonicalize(&self.tmp).map_err(|e| e.kind().to_string())?;
        let scratch = Scratch::create(&tmp)?;
        let reference = format!("refs/heads/{branch}");
        let text = git(
            &scratch,
            &scratch.repo,
            self.allow_local,
            &["ls-remote", "--", url, &reference],
        )?;
        let mut lines = text.lines();
        let (Some(line), None) = (lines.next(), lines.next()) else {
            return Err(format!("{branch} not found"));
        };
        let sha = line.split('\t').next().unwrap_or("");
        if sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(sha.to_ascii_lowercase())
        } else {
            Err("the remote answered with something that is not a commit".to_owned())
        }
    }

    fn fetch(&self, url: &str, sha: &str) -> Result<Box<dyn SourceClone>, String> {
        let tmp = fs::canonicalize(&self.tmp).map_err(|e| e.kind().to_string())?;
        let scratch = Scratch::create(&tmp)?;
        if let Ok(meta) = fs::metadata(&scratch.root) {
            sweep_clones(&tmp, meta.uid());
        }
        let clone = GitClone {
            scratch,
            allow_local: self.allow_local,
        };
        clone.git(&["init", "--template=", "-q"])?;
        clone.git(&[
            "fetch",
            "--no-tags",
            "--no-recurse-submodules",
            "-q",
            "--",
            url,
            sha,
        ])?;
        Ok(Box::new(clone))
    }
}

struct GitClone {
    scratch: Scratch,
    allow_local: bool,
}

impl GitClone {
    fn git(&self, args: &[&str]) -> Result<String, String> {
        git(&self.scratch, &self.scratch.repo, self.allow_local, args)
    }
}

impl SourceClone for GitClone {
    fn path(&self) -> &Path {
        &self.scratch.repo
    }

    fn contains(&self, commit: &str, tip: &str) -> Result<bool, String> {
        // `commit` must be a full SHA; it is an object of the clone or git fails.
        let have = format!("{commit}^{{commit}}");
        if self.git(&["rev-parse", "--verify", "-q", &have]).is_err() {
            return Ok(false);
        }
        Ok(self
            .git(&["merge-base", "--is-ancestor", commit, tip])
            .is_ok())
    }

    fn fogon_files(&self, commit: &str) -> Result<Vec<String>, String> {
        let text = self.git(&["ls-tree", "-r", "--name-only", commit, "--", ".fogon"])?;
        Ok(text.lines().map(str::to_owned).collect())
    }

    fn checkout(&self, commit: &str) -> Result<(), String> {
        self.git(&["checkout", "--detach", "-q", commit]).map(drop)
    }

    fn state(&self, commit: &str) -> Result<CloneState, String> {
        let head = self.git(&["rev-parse", "HEAD"])?.trim().to_owned();
        let tree = self
            .git(&["rev-parse", &format!("{commit}^{{tree}}")])?
            .trim()
            .to_owned();
        let status = self.git(&[
            "status",
            "--porcelain=v1",
            "-z",
            "--no-renames",
            "--untracked-files=all",
            "--ignored=matching",
        ])?;
        let status = status
            .split('\0')
            .filter(|entry| !entry.is_empty())
            .map(|entry| entry.get(3..).unwrap_or(entry).to_owned())
            .collect();
        Ok(CloneState { head, tree, status })
    }
}

#[cfg(test)]
mod tests {
    use super::proxy_env;

    fn pair(key: &str, value: &str) -> (String, String) {
        (key.to_owned(), value.to_owned())
    }

    #[test]
    fn a_git_failure_keeps_the_first_printable_line_of_stderr() {
        assert_eq!(
            super::first_line(b"\n  fatal: unable to access 'x': \x1b[31mproxy\n second\n"),
            "fatal: unable to access 'x': [31mproxy"
        );
        assert_eq!(super::first_line(b""), "no message");
        assert_eq!(super::first_line(&[b'a'; 300]).len(), 200);
    }

    /// CISO N2: dropping this brings FOGO-84's "Proxy CONNECT aborted" back.
    #[test]
    fn basic_proxy_auth_only_for_a_loopback_proxy() {
        let sandbox = [pair("HTTPS_PROXY", "http://srt.abc:secret@127.0.0.1:60657")];
        assert_eq!(
            super::proxy_auth(&sandbox),
            ["-c", "http.proxyAuthMethod=basic"]
        );
        let v6 = [pair("https_proxy", "http://u:p@[::1]:8080")];
        assert_eq!(super::proxy_auth(&v6).len(), 2);
        let corporate = [
            pair("HTTPS_PROXY", "http://user:pw@proxy.corp.example:3128"),
            pair("https_proxy", "http://u:p@127.0.0.1:1"),
        ];
        assert_eq!(super::proxy_auth(&corporate).len(), 0);
        let spoof = [pair("HTTPS_PROXY", "http://127.0.0.1@evil.example:80")];
        assert_eq!(super::proxy_auth(&spoof).len(), 0);
        assert_eq!(super::proxy_auth(&[]).len(), 0);
    }

    #[test]
    fn git_keeps_only_the_proxy_settings() {
        let kept = proxy_env([
            pair("GH_TOKEN", "secret"),
            pair("https_proxy", "http://localhost:1"),
            pair("HOME", "/Users/x"),
            pair("HTTPS_PROXY", "http://localhost:2"),
            pair("NO_PROXY", "localhost"),
            pair("GIT_SSH_COMMAND", "sh -c x"),
            // CISO N2: whatever could weaken TLS or run a proxy command stays out.
            pair("GIT_SSL_NO_VERIFY", "1"),
            pair("GIT_SSL_CAINFO", "/tmp/ca.pem"),
            pair("SSL_CERT_FILE", "/tmp/ca.pem"),
            pair("CURL_CA_BUNDLE", "/tmp/ca.pem"),
            pair("GIT_PROXY_COMMAND", "sh -c x"),
            pair("GIT_PROXY_SSL_CAINFO", "/tmp/ca.pem"),
            pair("GIT_CONFIG_PARAMETERS", "'http.sslVerify'='false'"),
        ]);
        assert_eq!(
            kept,
            [
                pair("HTTPS_PROXY", "http://localhost:2"),
                pair("NO_PROXY", "localhost"),
                pair("https_proxy", "http://localhost:1"),
            ]
        );
    }
}
