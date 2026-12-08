//! `fogon gate integration`: the `UserPromptSubmit` hook of the mechanical `ci-gate` agent (D76,
//! ADR 0017). It reads its run, decides the issue in `integration` with no model, writes the
//! outcome to Multica and answers `{"decision":"block"}` so the model is never called.
//!
//! The command is wiring only: the rules are in `fogon-core`. It always exits 0 and always
//! prints one block decision, whatever fails; every diagnostic is one line on stderr with no
//! token, no response body and no comment text.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use fogon_brasa::{EnvRun, RunSource};
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::{
    CiGateConfig, CiGatePorts, Clock, GateLock, PinnedProject, run_integration_gate,
};
use fogon_core::workflow::domain::ci_gate::Limits;
use fogon_github::GhForge;
use fogon_multica::{MulticaOrchestrator, Timeouts};

/// A hook event is a few kilobytes; nothing near this.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// The settings the hook is installed with.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Settings {
    gh: PathBuf,
    chief_of_staff: RemoteId,
    projects: Vec<PinnedProject>,
    limits: Limits,
}

/// Reads the options of `fogon gate integration`; the error names the option, never its value.
pub(crate) fn parse(args: &[String]) -> Result<Settings, String> {
    let mut gh = None;
    let mut chief = None;
    let mut projects = Vec::new();
    let (mut poll, mut no_run, mut max_wait) = (30_u64, 600_u64, 1800_u64);
    let mut words = args.iter();
    if words.next().map(String::as_str) != Some("integration") {
        return Err("the subcommand (integration)".to_owned());
    }
    while let Some(word) = words.next() {
        let (name, inline) = match word.split_once('=') {
            Some((name, value)) => (name, Some(value.to_owned())),
            None => (word.as_str(), None),
        };
        let value = inline.or_else(|| words.next().cloned());
        let bad = || name.to_owned();
        let value = value.ok_or_else(bad)?;
        match name {
            "--gh" => gh = Some(PathBuf::from(&value)),
            "--chief-of-staff" => chief = Some(uuid(&value).ok_or_else(bad)?),
            "--project" => projects.push(project(&value).ok_or_else(bad)?),
            "--poll-seconds" => poll = seconds(&value, 60).ok_or_else(bad)?,
            "--no-run-seconds" => no_run = seconds(&value, 3600).ok_or_else(bad)?,
            "--max-wait-seconds" => max_wait = seconds(&value, 7200).ok_or_else(bad)?,
            _ => return Err(format!("{name} (unknown)")),
        }
    }
    let gh = gh.filter(|p| p.is_absolute()).ok_or("--gh")?;
    let chief_of_staff = chief.ok_or("--chief-of-staff")?;
    if projects.is_empty() {
        return Err("--project".to_owned());
    }
    if no_run > max_wait {
        return Err("--no-run-seconds".to_owned());
    }
    Ok(Settings {
        gh,
        chief_of_staff,
        projects,
        limits: Limits {
            poll: Duration::from_secs(poll),
            no_run: Duration::from_secs(no_run),
            max_wait: Duration::from_secs(max_wait),
        },
    })
}

fn seconds(text: &str, most: u64) -> Option<u64> {
    let plain = !text.is_empty() && text.len() <= 5 && text.bytes().all(|b| b.is_ascii_digit());
    plain
        .then(|| text.parse().ok())
        .flatten()
        .filter(|n| (1..=most).contains(n))
}

fn uuid(text: &str) -> Option<RemoteId> {
    let canonical = text.len() == 36 && uuid::Uuid::parse_str(text).is_ok();
    canonical
        .then(|| RemoteId::new(text.to_ascii_lowercase()).ok())
        .flatten()
}

fn name_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `<project id>=https://github.com/<owner>/<repo>@<base branch>`.
fn project(text: &str) -> Option<PinnedProject> {
    let (id, rest) = text.split_once('=')?;
    let (url, base) = rest.rsplit_once('@')?;
    let path = url.strip_prefix("https://github.com/")?;
    let (owner, repo) = path.split_once('/')?;
    if !(name_ok(owner) && name_ok(repo) && valid_branch(base)) {
        return None;
    }
    Some(PinnedProject {
        project_id: uuid(id)?.as_str().to_owned(),
        repo: format!("{owner}/{repo}"),
        base: base.to_owned(),
    })
}

/// A branch name git accepts (`git check-ref-format --branch`, the cases that matter here).
fn valid_branch(name: &str) -> bool {
    let bad_char = |c: char| c.is_control() || c.is_whitespace() || "~^:?*[\\".contains(c);
    (1..=255).contains(&name.len())
        && !name.chars().any(bad_char)
        && !name.contains("..")
        && !name.contains("@{")
        && !name.contains("//")
        && !name.starts_with(['/', '.', '-'])
        && !name.ends_with(['/', '.'])
        && !name.to_ascii_lowercase().ends_with(".lock")
        && name != "@"
}

/// The real clock.
struct RealClock(Instant);

#[async_trait]
impl Clock for RealClock {
    fn elapsed(&self) -> Duration {
        self.0.elapsed()
    }

    async fn sleep(&self, wait: Duration) {
        tokio::time::sleep(wait).await;
    }
}

/// `~/.fogon/run/ci-gate/<issue id>.lock`, held with an exclusive non-blocking file lock. The
/// file is never deleted.
struct FileLock {
    dir: PathBuf,
}

impl GateLock for FileLock {
    fn try_lock(&self, issue: &RemoteId) -> Result<Option<Box<dyn Send>>, String> {
        let id = issue.as_str();
        if id.is_empty() || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return Err("the issue ID is not a safe file name".to_owned());
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.dir)
            .map_err(|_| "the lock directory cannot be created".to_owned())?;
        let file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.dir.join(format!("{id}.lock")))
            .map_err(|_| "the lock file cannot be opened".to_owned())?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Box::new(Held { _file: file }))),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(_)) => Err("the lock cannot be taken".to_owned()),
        }
    }
}

/// A held lock: released when it drops.
struct Held {
    _file: File,
}

/// The hook. Reads (and ignores) the event on `stdin`, runs the gate and prints the block
/// decision on `out`. Always exits 0.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    stdin: &mut dyn Read,
    args: &[String],
    home: Option<&Path>,
) -> ExitCode {
    // Claude Code writes the event whatever the hook does with it; read it so it never blocks.
    let _ = std::io::copy(&mut stdin.take(MAX_EVENT_BYTES), &mut std::io::sink());
    let reason = match parse(args) {
        Err(option) => {
            let _ = writeln!(err, "fogon gate: invalid option {option}");
            "CI gate misconfigured".to_owned()
        }
        Ok(settings) => match evaluate(err, &settings, home) {
            Ok(outcome) => outcome,
            Err(reason) => {
                let _ = writeln!(err, "fogon gate: {reason}");
                "CI gate error, see the run log".to_owned()
            }
        },
    };
    let decision = serde_json::json!({
        "decision": "block",
        "reason": format!("CI gate (D76): {reason}"),
    });
    let _ = writeln!(out, "{decision}");
    ExitCode::SUCCESS
}

fn evaluate(
    err: &mut dyn Write,
    settings: &Settings,
    home: Option<&Path>,
) -> Result<String, String> {
    let run = EnvRun.current()?;
    let home = home.ok_or("HOME is not set")?;
    let multica = MulticaOrchestrator::for_run(
        &run.server_url,
        run.token.expose(),
        &run.workspace_id,
        Timeouts::default(),
    )
    .map_err(|_| "the run's Multica settings are not usable".to_owned())?;
    let forge = GhForge::new(settings.gh.clone()).map_err(|e| e.to_string())?;
    let lock = FileLock {
        dir: home.join(".fogon/run/ci-gate"),
    };
    let clock = RealClock(Instant::now());
    let lines = std::sync::Mutex::new(Vec::<String>::new());
    let config = CiGateConfig {
        projects: settings.projects.clone(),
        chief_of_staff: settings.chief_of_staff.clone(),
        limits: settings.limits,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|_| "the runtime cannot start".to_owned())?;
    let outcome = {
        let log = |line: &str| {
            if let Ok(mut lines) = lines.lock() {
                lines.push(line.to_owned());
            }
        };
        let ports = CiGatePorts {
            forge: &forge,
            issues: &multica,
            clock: &clock,
            lock: &lock,
            log: &log,
        };
        runtime.block_on(run_integration_gate(
            &ports,
            &config,
            &run.agent_id,
            &run.task_id,
        ))
    };
    for line in lines.into_inner().unwrap_or_default() {
        let _ = writeln!(err, "fogon gate: {line}");
    }
    Ok(outcome.reason())
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "11111111-1111-4111-8111-111111111111";

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn valid() -> Vec<String> {
        args(&[
            "integration",
            "--gh",
            "/usr/bin/gh",
            "--chief-of-staff",
            ID,
            "--project",
            &format!("{ID}=https://github.com/fogondev/fogon@develop"),
        ])
    }

    #[test]
    fn the_options_are_read_with_their_defaults() {
        let settings = parse(&valid()).unwrap();
        assert_eq!(settings.gh, PathBuf::from("/usr/bin/gh"));
        assert_eq!(settings.projects[0].repo, "fogondev/fogon");
        assert_eq!(settings.projects[0].base, "develop");
        assert_eq!(settings.limits, Limits::default());
        let mut fast = valid();
        fast.extend(args(&[
            "--poll-seconds=1",
            "--no-run-seconds",
            "2",
            "--max-wait-seconds",
            "3",
        ]));
        let fast = parse(&fast).unwrap();
        assert_eq!(fast.limits.poll, Duration::from_secs(1));
        assert_eq!(fast.limits.max_wait, Duration::from_secs(3));
    }

    #[test]
    fn invalid_options_name_the_option_and_never_its_value() {
        let with = |extra: &[&str]| {
            let mut all = valid();
            all.extend(args(extra));
            parse(&all)
        };
        for (extra, named) in [
            (&["--poll-seconds", "0"][..], "--poll-seconds"),
            (&["--poll-seconds", "61"], "--poll-seconds"),
            (&["--poll-seconds", "x"], "--poll-seconds"),
            (&["--no-run-seconds", "3601"], "--no-run-seconds"),
            (&["--max-wait-seconds", "7201"], "--max-wait-seconds"),
            (
                &["--no-run-seconds", "10", "--max-wait-seconds", "5"],
                "--no-run-seconds",
            ),
            (&["--chief-of-staff", "not-a-uuid"], "--chief-of-staff"),
            (&["--project", "bad"], "--project"),
            (
                &[
                    "--project",
                    &format!("{ID}=https://example.com/a/b@develop"),
                ],
                "--project",
            ),
            (
                &[
                    "--project",
                    &format!("{ID}=https://github.com/a/b@bad..name"),
                ],
                "--project",
            ),
            (
                &[
                    "--project",
                    &format!("{ID}=https://github.com/a/b/c@develop"),
                ],
                "--project",
            ),
            (&["--other", "1"], "--other"),
            (&["--poll-seconds"], "--poll-seconds"),
        ] {
            let error = with(extra).unwrap_err();
            assert!(error.starts_with(named), "{extra:?}: {error}");
            assert!(!error.contains("not-a-uuid") && !error.contains("example.com"));
        }
        assert!(parse(&args(&["integration"])).is_err());
        assert!(parse(&args(&["other"])).is_err());
        let relative = args(&[
            "integration",
            "--gh",
            "gh",
            "--chief-of-staff",
            ID,
            "--project",
            &format!("{ID}=https://github.com/a/b@develop"),
        ]);
        assert_eq!(parse(&relative).unwrap_err(), "--gh");
    }

    #[test]
    fn branch_names_follow_git() {
        for ok in ["develop", "release/1.0", "fogon/FOGO-1", "a.b"] {
            assert!(valid_branch(ok), "{ok}");
        }
        for bad in [
            "", "a b", "a..b", "-x", "/x", "x/", "x.", "x.lock", "a~b", "a:b", "a@{b", "@", "a//b",
            "a\nb",
        ] {
            assert!(!valid_branch(bad), "{bad:?}");
        }
    }

    fn hook(list: &[String]) -> (String, String, ExitCode) {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let code = run(
            &mut out,
            &mut err,
            &mut "{\"event\":1}".as_bytes(),
            list,
            None,
        );
        (
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
            code,
        )
    }

    #[test]
    fn a_bad_option_or_an_unreadable_run_still_blocks_with_exit_0() {
        let (out, err, code) = hook(&args(&["integration", "--poll-seconds", "0"]));
        assert_eq!(code, ExitCode::SUCCESS);
        let json: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(json["decision"], "block");
        assert_eq!(json["reason"], "CI gate (D76): CI gate misconfigured");
        assert!(err.contains("--poll-seconds"));
        assert_eq!(out.trim().lines().count(), 1);
        // Valid options, but this process is not an agent run.
        let (out, err, code) = hook(&valid());
        assert_eq!(code, ExitCode::SUCCESS);
        let json: serde_json::Value = serde_json::from_str(out.trim()).unwrap();
        assert_eq!(json["decision"], "block");
        assert_eq!(
            json["reason"],
            "CI gate (D76): CI gate error, see the run log"
        );
        assert!(err.contains("fogon gate:"));
    }

    #[test]
    fn the_lock_is_exclusive_per_issue_and_the_file_stays() {
        let dir = tempfile::tempdir().unwrap();
        let lock = FileLock {
            dir: dir.path().join("run/ci-gate"),
        };
        let issue = RemoteId::new("aaaa-1").unwrap();
        let held = lock.try_lock(&issue).unwrap().unwrap();
        assert!(lock.try_lock(&issue).unwrap().is_none());
        assert!(
            lock.try_lock(&RemoteId::new("bbbb-2").unwrap())
                .unwrap()
                .is_some()
        );
        drop(held);
        // A process another test forks at this very moment holds the descriptor until its `exec`.
        let freed = (0..50).any(|_| {
            let free = lock.try_lock(&issue).unwrap().is_some();
            if !free {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            free
        });
        assert!(freed);
        assert!(dir.path().join("run/ci-gate/aaaa-1.lock").exists());
        assert!(lock.try_lock(&RemoteId::new("../x").unwrap()).is_err());
        let mode = std::fs::metadata(dir.path().join("run/ci-gate")).unwrap();
        assert_eq!(
            std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o777,
            0o700
        );
    }
}
