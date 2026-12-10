//! `fogon eval setup`, the hidden `fogon eval container-turn` and the eval lines of `fogon doctor`
//! (FOGO-59 Part E2): the wiring of the container engine, the keychain and the terminal.

use std::fs::OpenOptions;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::FileTypeExt;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use fogon_core::evals::application::{AgentProvider, ProseGrader};

use fogon_core::evals::application::{
    ContainerEngine, SetupPorts, SetupRequest, Terminal, eval_doctor_lines, eval_setup,
};
use fogon_core::evals::domain::{
    ContainerSpec, EVAL_IMAGE, HostContext, MountFact, PreflightHost, ProcessFacts, image_tag,
    parse_mountinfo, parse_process_status, preflight, refuse_agent_context,
};
use fogon_core::factory::application::CredentialStore;
use fogon_docker::DockerEngine;
use fogon_evals::{DOCKERFILE, image_context};

use crate::say;

/// The `docker` client: `$FOGON_DOCKER` when set (another Docker-compatible client, or a test's
/// stand-in), else `docker`.
pub(crate) fn engine() -> DockerEngine {
    DockerEngine::new(std::env::var_os("FOGON_DOCKER").unwrap_or_else(|| "docker".into()))
}

/// The image tag of the tree at `root`, when it is a Fogón source tree.
pub(crate) fn tag_of(root: &Path) -> std::io::Result<Option<String>> {
    Ok(image_context(root)?.map(|files| {
        let files: Vec<(&str, &[u8])> = files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
            .collect();
        image_tag(&files)
    }))
}

/// The three eval lines of the doctor, never an error: a tree that cannot be read is "not checked".
pub(crate) fn doctor_lines(store: &dyn CredentialStore) -> Vec<String> {
    let tag = std::env::current_dir()
        .ok()
        .and_then(|root| tag_of(&root).ok().flatten());
    eval_doctor_lines(&engine(), store, tag.as_deref())
}

/// Who started the process, from its environment and `id -un`.
pub(crate) struct ProcessHost;

impl HostContext for ProcessHost {
    fn is_set(&self, name: &str) -> bool {
        std::env::var_os(name).is_some()
    }

    fn any_with_prefix(&self, prefix: &str) -> bool {
        std::env::vars_os().any(|(name, _)| name.to_string_lossy().starts_with(prefix))
    }

    fn os_user(&self) -> Option<String> {
        id("-un")
    }
}

/// One answer of `id`.
pub(crate) fn id(flag: &str) -> Option<String> {
    let output = Command::new("id").arg(flag).output().ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The controlling terminal, `/dev/tty`: never stdin.
struct Tty;

impl Terminal for Tty {
    fn available(&self) -> bool {
        OpenOptions::new()
            .read(true)
            .write(true)
            .open("/dev/tty")
            .is_ok()
    }

    fn hidden(&mut self, question: &str) -> std::io::Result<String> {
        rpassword::prompt_password(question)
    }

    fn confirm(&mut self, question: &str) -> std::io::Result<bool> {
        let mut tty = OpenOptions::new().read(true).write(true).open("/dev/tty")?;
        write!(tty, "{question}")?;
        tty.flush()?;
        let mut answer = String::new();
        BufReader::new(tty).read_line(&mut answer)?;
        Ok(matches!(answer.trim().to_lowercase().as_str(), "y" | "yes"))
    }
}

/// What `fogon eval setup` was asked.
#[derive(Debug, clap::Args)]
pub(crate) struct SetupArgs {
    /// Delete the stored eval token and do nothing else.
    #[arg(long)]
    pub(crate) forget: bool,
    /// Build the image again even when it is present, and offer to replace the token.
    #[arg(long)]
    pub(crate) rebuild: bool,
}

/// `fogon eval setup`: exit code 0 when done, 2 on any refusal or failure.
pub(crate) fn setup(
    out: &mut dyn Write,
    err: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &SetupArgs,
) -> ExitCode {
    match setup_inner(out, store, args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            say(err, &format!("error: {message}"));
            ExitCode::from(2)
        }
    }
}

fn setup_inner(
    out: &mut dyn Write,
    store: &dyn CredentialStore,
    args: &SetupArgs,
) -> Result<(), String> {
    // Before anything else: nothing is read, built or asked in an agent session.
    if let Some(reason) = refuse_agent_context(&ProcessHost) {
        return Err(reason);
    }
    let root = std::env::current_dir().map_err(|e| e.to_string())?;
    let tag = tag_of(&root).map_err(|e| format!("cannot read the build context: {e}"))?;
    // `--forget` only touches the keychain: it needs no source tree.
    let tag = match tag {
        Some(tag) => tag,
        None if args.forget => String::new(),
        None => {
            return Err(format!(
                "run it from the root of the Fogón repository (no {DOCKERFILE} here)"
            ));
        }
    };
    let home = std::env::var_os("HOME").ok_or("HOME is not set")?;
    let run_root = PathBuf::from(home).join(format!(".fogon/eval-smoke-{}", std::process::id()));
    let user = (
        id("-u").and_then(|v| v.parse().ok()).unwrap_or(0),
        id("-g").and_then(|v| v.parse().ok()).unwrap_or(0),
    );
    let image = format!("{EVAL_IMAGE}:{tag}");
    let name = format!("fogon-eval-smoke-{}", std::process::id());
    let root_text = run_root.to_string_lossy();
    let smoke = ContainerSpec::new(&name, &image, user, &root_text, &["--preflight-only"])
        .map_err(|e| e.to_string())?;
    let request = SetupRequest {
        forget: args.forget,
        rebuild: args.rebuild,
        tag: &tag,
        dockerfile: DOCKERFILE,
        context: ".",
        smoke: &smoke,
    };
    let engine = engine();
    let mut terminal = Tty;
    let mut ports = SetupPorts {
        host: &ProcessHost,
        engine: &engine as &dyn ContainerEngine,
        store,
        terminal: &mut terminal,
    };
    // The smoke check mounts a throwaway run root under the home directory (Colima shares it).
    let prepare = std::fs::create_dir_all(run_root.join("run"))
        .and_then(|()| std::fs::create_dir_all(run_root.join("home")));
    let result = prepare
        .map_err(|e| format!("cannot create {}: {e}", run_root.display()))
        .and_then(|()| eval_setup(&mut ports, &request, out).map_err(|e| e.0));
    let _ = std::fs::remove_dir_all(&run_root);
    result
}

/// The container as the process inside it sees it, read from `/proc` and the file system.
struct ContainerHost;

impl ContainerHost {
    fn read(path: &str) -> String {
        std::fs::read_to_string(path).unwrap_or_default()
    }
}

impl PreflightHost for ContainerHost {
    fn env_names(&self) -> Vec<String> {
        std::env::vars_os()
            .map(|(name, _)| name.to_string_lossy().into_owned())
            .collect()
    }

    fn env_value(&self, name: &str) -> Option<String> {
        std::env::var_os(name).map(|v| v.to_string_lossy().into_owned())
    }

    fn homes(&self) -> Vec<String> {
        let mut homes: Vec<String> = std::env::var("HOME").into_iter().collect();
        let uid = Self::read("/proc/self/status")
            .lines()
            .find_map(|l| l.strip_prefix("Uid:"))
            .and_then(|l| l.split_whitespace().next().map(str::to_owned));
        let passwd = Self::read("/etc/passwd");
        let from_passwd = passwd.lines().find_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            (fields.get(2).copied() == uid.as_deref())
                .then(|| fields.get(5).map(|h| (*h).to_owned()))
                .flatten()
        });
        homes.extend(from_passwd);
        homes
    }

    fn exists(&self, path: &str) -> bool {
        Path::new(path).exists()
    }

    fn has_ssh_key(&self, home: &str) -> bool {
        let Ok(entries) = std::fs::read_dir(Path::new(home).join(".ssh")) else {
            return false;
        };
        entries.flatten().any(|entry| {
            std::fs::read(entry.path()).is_ok_and(|bytes| {
                let head = &bytes[..bytes.len().min(4096)];
                String::from_utf8_lossy(head).contains("PRIVATE KEY")
            })
        })
    }

    fn has_credential_helper(&self, home: &str) -> bool {
        [
            format!("{home}/.gitconfig"),
            format!("{home}/.config/git/config"),
            "/etc/gitconfig".to_owned(),
        ]
        .iter()
        .any(|path| {
            let text = Self::read(path);
            text.contains("[credential") && text.contains("helper")
        })
    }

    fn has_socket_under(&self, dir: &str) -> bool {
        fn walk(dir: &Path, depth: u32) -> bool {
            let Ok(entries) = std::fs::read_dir(dir) else {
                return false;
            };
            entries.flatten().any(|entry| match entry.file_type() {
                Ok(kind) if kind.is_socket() => true,
                Ok(kind) if kind.is_dir() && depth < 12 => walk(&entry.path(), depth + 1),
                _ => false,
            })
        }
        walk(Path::new(dir), 0)
    }

    fn process(&self) -> ProcessFacts {
        // When the kernel's answer cannot be read, assume the worst.
        parse_process_status(&Self::read("/proc/self/status")).unwrap_or(ProcessFacts {
            uid: 0,
            cap_bnd: u64::MAX,
            no_new_privs: false,
        })
    }

    fn mounts(&self) -> Vec<MountFact> {
        parse_mountinfo(&Self::read("/proc/self/mountinfo"))
    }

    fn init_comm(&self) -> Option<String> {
        std::fs::read_to_string("/proc/1/comm")
            .ok()
            .map(|name| name.trim().to_owned())
    }

    fn interfaces(&self) -> Vec<String> {
        // When the directory cannot be read, say there are too many: the check fails closed.
        std::fs::read_dir("/sys/class/net").map_or_else(
            |_| vec!["?".to_owned(), "?".to_owned(), "?".to_owned()],
            |entries| {
                entries
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect()
            },
        )
    }
}

/// Where the host put the role's permissions source, as the container sees it.
const SOURCE_DIR: &str = "/eval/config/permissions-source";
/// The guard in the image, and Claude Code.
const GUARD: &str = "/opt/fogon/bin/fogon";
const CLAUDE: &str = "/usr/local/bin/claude";
/// How long the login probe may take, and the most of its output that is read.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const PROBE_MAX_OUTPUT: u64 = 64 * 1024;

/// The refusal line of the turn's steps before Claude Code starts (exit 3).
fn refused(reason: &str) -> String {
    format!("preflight: refused: {reason}")
}

/// Step 3 and 4 of E16: the role of the permissions source, which must be the role of
/// `CLAUDE_CONFIG_DIR`, installed under `config_root` for the guard at `guard`.
fn install_role(
    source_dir: &Path,
    config_root: &Path,
    guard: &str,
    claude_config_dir: Option<&str>,
) -> Result<String, String> {
    let (role, source) =
        fogon_claude_code::read_source(source_dir).map_err(|reason| refused(&reason))?;
    if claude_config_dir != Some(fogon_claude_code::config_dir_of(&role).as_str()) {
        return Err(refused("permissions source missing or ambiguous"));
    }
    fogon_claude_code::install_from_source(&role, &source, guard, config_root)
        .map_err(|reason| refused(&reason))?;
    Ok(role)
}

/// Step 5 of E16: `claude auth status` says logged in with the stored token. Nothing it prints is
/// shown.
fn logged_in_with_token(claude: &Path, args: &[String]) -> bool {
    logged_in_within(claude, args, PROBE_TIMEOUT)
}

/// How long after the probe ended its output is waited for: a grandchild that keeps the pipe open
/// must not hold the entrypoint past its deadline (N-C of FOGO-72).
const PROBE_DRAIN: Duration = Duration::from_millis(500);

fn logged_in_within(claude: &Path, args: &[String], timeout: Duration) -> bool {
    use std::io::Read;
    use std::process::Stdio;

    let Ok(mut child) = Command::new(claude)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return false;
    };
    let Some(stdout) = child.stdout.take() else {
        return false;
    };
    // The reader runs apart, so a probe that prints nothing cannot outlive the deadline. It is
    // never joined: it is dropped when its output does not come.
    let (sender, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stdout.take(PROBE_MAX_OUTPUT).read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if started.elapsed() < timeout => {
                std::thread::sleep(Duration::from_millis(20));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };
    let bytes = received.recv_timeout(PROBE_DRAIN).unwrap_or_default();
    status.is_some_and(|status| {
        fogon_host_runtime::logged_in_method(status.code(), &bytes).as_deref()
            == Some("oauth_token")
    })
}

/// The names under `dir`, sorted; `None` when it cannot be read.
fn names_in(dir: &Path) -> Option<Vec<String>> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .ok()?
        .map(|e| e.ok().map(|e| e.file_name().to_string_lossy().into_owned()))
        .collect::<Option<_>>()?;
    names.sort();
    Some(names)
}

/// The grader's mount (G5, G6 step 2, CISO N4): `CLAUDE_CONFIG_DIR` is the grader's, no
/// permissions source exists, `/eval` holds only `config/`, `run/` and `tmp/`, `config/` holds
/// exactly `grader/claude/settings.json` (a regular file with the exact bytes of the grader's
/// settings) and nothing else, and `run/` and `tmp/` are empty.
fn check_grader_mount(root: &Path, config_dir: Option<&str>, settings: &str) -> Result<(), ()> {
    let claude = root.join("config/grader/claude");
    let same = |a: Option<Vec<String>>, b: &[&str]| a.is_some_and(|a| a == b);
    let regular = std::fs::symlink_metadata(claude.join("settings.json"))
        .is_ok_and(|m| m.file_type().is_file());
    let ok = config_dir == claude.to_str()
        && !root.join("config/permissions-source").exists()
        && same(names_in(root), &["config", "run", "tmp"])
        && same(names_in(&root.join("config")), &["grader"])
        && same(names_in(&root.join("config/grader")), &["claude"])
        && same(names_in(&claude), &["settings.json"])
        && regular
        && std::fs::read(claude.join("settings.json")).is_ok_and(|b| b == settings.as_bytes())
        && same(names_in(&root.join("run")), &[])
        && same(names_in(&root.join("tmp")), &[]);
    if ok { Ok(()) } else { Err(()) }
}

/// `fogon eval container-turn`: the image's entrypoint (E16). The preflight, then the role's
/// permissions are installed from the source the host wrote, the login is probed, and Claude Code
/// replaces this process with `args`.
pub(crate) fn container_turn(
    out: &mut dyn Write,
    err: &mut dyn Write,
    preflight_only: bool,
    grader: bool,
    args: &[String],
) -> ExitCode {
    if !Path::new("/.dockerenv").exists() {
        say(
            err,
            "error: container-turn only runs inside the eval container",
        );
        return ExitCode::from(2);
    }
    if let Some(finding) = preflight(&ContainerHost).first() {
        // One line naming the finding, never a value.
        say(out, &refused(&finding.to_string()));
        return ExitCode::from(3);
    }
    if preflight_only {
        say(out, "preflight: ok");
        return ExitCode::SUCCESS;
    }
    let config_dir = std::env::var("CLAUDE_CONFIG_DIR").ok();
    if grader {
        // A grader call installs no role: its mount holds only its own settings (G6).
        let settings = fogon_claude_code::ClaudeCodeGrader.settings();
        if check_grader_mount(Path::new("/eval"), config_dir.as_deref(), &settings).is_err() {
            say(out, &refused("grader config"));
            return ExitCode::from(3);
        }
    } else if let Err(line) = install_role(
        Path::new(SOURCE_DIR),
        Path::new("/eval/config"),
        GUARD,
        config_dir.as_deref(),
    ) {
        say(out, &line);
        return ExitCode::from(3);
    }
    let probe = fogon_claude_code::ClaudeCodeProvider.login_probe_args();
    if !logged_in_with_token(Path::new(CLAUDE), &probe) {
        say(out, &refused("not logged in with the stored token"));
        return ExitCode::from(3);
    }
    let error = Command::new(CLAUDE).args(args).exec();
    say(
        err,
        &format!("error: cannot start claude: {:?}", error.kind()),
    );
    ExitCode::from(2)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic
mod turn_tests {
    use std::os::unix::fs::PermissionsExt;

    use fogon_core::evals::application::InstallRenderer;

    use super::*;

    fn write_source(dir: &Path, role: &str, attribution: bool) {
        let policy = fogon_core::factory::application::RolePolicy {
            role: role.to_owned(),
            write: vec!["**".into()],
            deny_write: vec![],
            commands: vec!["git".into()],
            multica: vec![],
            network: false,
            git_scope: None,
            gh: None,
            turn_meter: false,
        };
        let renderer =
            fogon_claude_code::ClaudeInstallRenderer::new(vec![policy], GUARD, attribution);
        std::fs::write(
            dir.join(format!("{role}.json")),
            renderer.source(role).unwrap(),
        )
        .unwrap();
    }

    fn claude_dir(role: &str) -> String {
        fogon_claude_code::config_dir_of(role)
    }

    #[test]
    fn the_role_is_installed_only_when_it_matches_the_config_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        std::fs::create_dir(&source).unwrap();
        write_source(&source, "developer", true);
        let root = tmp.path().join("config");
        std::fs::create_dir(&root).unwrap();
        let role = install_role(&source, &root, GUARD, Some(&claude_dir("developer"))).unwrap();
        assert_eq!(role, "developer");
        assert!(root.join("roles/developer/claude/settings.json").is_file());
        // A different role in CLAUDE_CONFIG_DIR, or none, refuses.
        for config in [Some(claude_dir("architect")), None] {
            let line = install_role(&source, &root, GUARD, config.as_deref()).unwrap_err();
            assert_eq!(
                line,
                "preflight: refused: permissions source missing or ambiguous"
            );
        }
    }

    #[test]
    fn zero_two_or_linked_sources_refuse() {
        let tmp = tempfile::tempdir().unwrap();
        let source = tmp.path().join("source");
        std::fs::create_dir(&source).unwrap();
        let root = tmp.path().join("config");
        std::fs::create_dir(&root).unwrap();
        let config = claude_dir("developer");
        assert!(install_role(&source, &root, GUARD, Some(&config)).is_err());
        write_source(&source, "developer", true);
        write_source(&source, "architect", true);
        assert!(install_role(&source, &root, GUARD, Some(&config)).is_err());
        std::fs::remove_file(source.join("architect.json")).unwrap();
        std::fs::remove_file(source.join("developer.json")).unwrap();
        let elsewhere = tmp.path().join("elsewhere.json");
        write_source(tmp.path(), "elsewhere", true);
        std::os::unix::fs::symlink(&elsewhere, source.join("developer.json")).unwrap();
        assert!(install_role(&source, &root, GUARD, Some(&config)).is_err());
    }

    fn fake_claude(dir: &Path, body: &str) -> PathBuf {
        let path = dir.join("claude");
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn the_login_probe_accepts_only_a_logged_in_oauth_token() {
        let tmp = tempfile::tempdir().unwrap();
        let args = vec!["auth".to_owned(), "status".to_owned()];
        let probe = |body: &str| logged_in_with_token(&fake_claude(tmp.path(), body), &args);
        assert!(probe(
            r#"echo '{"loggedIn":true,"authMethod":"oauth_token"}'"#
        ));
        assert!(!probe(
            r#"echo '{"loggedIn":true,"authMethod":"claude.ai"}'"#
        ));
        assert!(!probe(
            r#"echo '{"loggedIn":false,"authMethod":"none"}'; exit 1"#
        ));
        assert!(!probe("echo not json"));
        assert!(!probe(
            r#"echo '{"loggedIn":true,"authMethod":"oauth_token"}'; exit 1"#
        ));
        assert!(!logged_in_with_token(&tmp.path().join("missing"), &args));
    }

    #[test]
    fn a_probe_whose_child_keeps_the_pipe_open_returns_within_the_deadline_and_a_second() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = fake_claude(tmp.path(), "sleep 30 &\nsleep 30");
        let started = Instant::now();
        let args = vec!["auth".to_owned(), "status".to_owned()];
        assert!(!logged_in_within(
            &claude,
            &args,
            Duration::from_millis(300)
        ));
        assert!(
            started.elapsed() < Duration::from_millis(1300),
            "{:?}",
            started.elapsed()
        );
    }

    const SETTINGS: &str = "{\"x\": 1}\n";

    fn grader_mount(root: &Path) -> String {
        let claude = root.join("config/grader/claude");
        std::fs::create_dir_all(&claude).unwrap();
        std::fs::create_dir_all(root.join("run")).unwrap();
        std::fs::create_dir_all(root.join("tmp")).unwrap();
        std::fs::write(claude.join("settings.json"), SETTINGS).unwrap();
        claude.to_string_lossy().into_owned()
    }

    #[test]
    fn the_grader_mount_is_accepted_only_exactly_as_it_is_made() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let config = grader_mount(root);
        assert!(check_grader_mount(root, Some(&config), SETTINGS).is_ok());
        // Another config dir, or none, and settings that are not the compiled ones.
        assert!(check_grader_mount(root, Some("/eval/config/roles/x/claude"), SETTINGS).is_err());
        assert!(check_grader_mount(root, None, SETTINGS).is_err());
        assert!(check_grader_mount(root, Some(&config), "{}\n").is_err());
        let refuses = |change: &dyn Fn(&Path)| {
            let tmp = tempfile::tempdir().unwrap();
            let config = grader_mount(tmp.path());
            change(tmp.path());
            assert!(check_grader_mount(tmp.path(), Some(&config), SETTINGS).is_err());
        };
        refuses(&|r| std::fs::write(r.join("config/permissions-source"), "").unwrap());
        refuses(&|r| std::fs::write(r.join("extra"), "").unwrap());
        refuses(&|r| std::fs::write(r.join("run/file"), "").unwrap());
        refuses(&|r| std::fs::write(r.join("tmp/file"), "").unwrap());
        refuses(&|r| std::fs::write(r.join("config/grader/claude/CLAUDE.md"), "").unwrap());
        refuses(&|r| std::fs::create_dir(r.join("config/grader/claude/skills")).unwrap());
        refuses(&|r| std::fs::write(r.join("config/other"), "").unwrap());
        refuses(&|r| {
            let settings = r.join("config/grader/claude/settings.json");
            std::fs::remove_file(&settings).unwrap();
            // The target has the exact bytes: only the link makes it refuse.
            let target = std::env::temp_dir().join("fogon-grader-link-target.json");
            std::fs::write(&target, SETTINGS).unwrap();
            std::os::unix::fs::symlink(&target, settings).unwrap();
        });
    }
}
