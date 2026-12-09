//! `fogon eval setup` and `fogon eval container-turn` as a user runs them (FOGO-59 E2, AC 59, 62).
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A `docker` that records every call, so a test can prove none was made.
fn recording_docker(dir: &Path) -> PathBuf {
    let path = dir.join("docker");
    let log = dir.join("calls");
    std::fs::write(
        &path,
        format!("#!/bin/sh\necho \"$@\" >> {}\nexit 1\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

/// The binary with every agent marker removed, then `env` set.
fn fogon_command(env: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    for name in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "FOGON_AGENT_CLI_STATE",
    ] {
        command.env_remove(name);
    }
    for (name, _) in std::env::vars().filter(|(n, _)| n.starts_with("MULTICA_")) {
        command.env_remove(name);
    }
    for (name, value) in env {
        command.env(name, value);
    }
    command
}

fn run(args: &[&str], env: &[(&str, &str)], docker: &Path) -> Output {
    fogon_command(env)
        .args(args)
        .env("FOGON_DOCKER", docker)
        .output()
        .unwrap()
}

#[test]
fn each_agent_marker_refuses_setup_before_any_engine_call() {
    let dir = tempfile::tempdir().unwrap();
    let docker = recording_docker(dir.path());
    for marker in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "MULTICA_CLI_PATH",
        "MULTICA_TASK_ID",
        "FOGON_AGENT_CLI_STATE",
    ] {
        let output = run(&["eval", "setup"], &[(marker, "1")], &docker);
        assert_eq!(output.status.code(), Some(2), "{marker}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("real runs cannot start inside an agent session"),
            "{stderr}"
        );
        assert!(
            !dir.path().join("calls").exists(),
            "{marker}: the engine was called"
        );
    }
}

#[test]
fn setup_outside_the_repository_root_says_where_to_run_it() {
    // The brigade's own account is refused before the tree is read (N11): nothing to see here.
    let me = Command::new("id").arg("-un").output().unwrap();
    if me.stdout.trim_ascii() == b"fogon" {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let docker = recording_docker(dir.path());
    let output = fogon_command(&[("FOGON_DOCKER", docker.to_str().unwrap())])
        .args(["eval", "setup"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("root of the Fogón repository"));
}

#[test]
fn container_turn_refuses_to_run_outside_a_container() {
    if Path::new("/.dockerenv").exists() {
        return; // this test is about a host
    }
    let output = fogon_command(&[])
        .args(["eval", "container-turn", "--preflight-only"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("only runs inside the eval container")
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

#[test]
fn container_turn_is_hidden_from_the_help() {
    let output = fogon_command(&[])
        .args(["eval", "--help"])
        .output()
        .unwrap();
    let help = String::from_utf8_lossy(&output.stdout);
    assert!(help.contains("setup"));
    assert!(!help.contains("container-turn"));
}

/// The opt-in engine: the image to test and a run root under the home directory (Colima shares
/// it with its VM, the system temp directory it does not). `None` unless `FOGON_TEST_DOCKER=1`
/// and `FOGON_TEST_IMAGE` are set.
struct Engine {
    image: String,
    home: String,
    root: tempfile::TempDir,
    user: String,
}

impl Engine {
    fn from_env() -> Option<Self> {
        let (Ok("1"), Ok(image), Ok(home)) = (
            std::env::var("FOGON_TEST_DOCKER").as_deref(),
            std::env::var("FOGON_TEST_IMAGE"),
            std::env::var("HOME"),
        ) else {
            return None;
        };
        let root = tempfile::tempdir_in(&home).unwrap();
        std::fs::create_dir_all(root.path().join("run")).unwrap();
        std::fs::create_dir_all(root.path().join("home")).unwrap();
        let id = |flag| {
            let output = Command::new("id").arg(flag).output().unwrap();
            String::from_utf8(output.stdout).unwrap().trim().to_owned()
        };
        let user = format!("{}:{}", id("-u"), id("-g"));
        Some(Self {
            image,
            home,
            root,
            user,
        })
    }

    /// The image's preflight under E12's flags, plus `extra`.
    fn docker(&self, extra: &[String]) -> Output {
        let mut args: Vec<String> = [
            "run",
            "--rm",
            "--init",
            "--user",
            &self.user,
            "--read-only",
            "--tmpfs",
            "/tmp:rw,nosuid,nodev,size=512m",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "-e",
            "HOME=/eval/home",
            "--workdir",
            "/eval/run",
            "--mount",
        ]
        .map(String::from)
        .into();
        args.push(format!(
            "type=bind,source={},target=/eval",
            self.root.path().display()
        ));
        args.extend(extra.iter().cloned());
        args.extend([self.image.clone(), "--preflight-only".to_owned()]);
        Command::new("docker").args(args).output().unwrap()
    }
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Opt-in (`FOGON_TEST_DOCKER=1` and a built image in `FOGON_TEST_IMAGE`): the image's own
/// preflight under the flags of E12, without a token. It never calls the Anthropic API.
#[test]
fn the_built_image_passes_its_preflight_and_refuses_what_it_must() {
    let Some(engine) = Engine::from_env() else {
        return;
    };
    let home = engine.home.clone();
    let docker = |extra: &[String]| engine.docker(extra);

    let ok = docker(&[]);
    assert_eq!(stdout(&ok).trim(), "preflight: ok", "{ok:?}");
    assert_eq!(ok.status.code(), Some(0));

    // A host key mounted in: refused, naming the finding.
    let ssh = tempfile::tempdir_in(&home).unwrap();
    std::fs::write(
        ssh.path().join("id_ed25519"),
        "-----BEGIN OPENSSH PRIVATE KEY-----\n",
    )
    .unwrap();
    let mount = format!(
        "type=bind,source={},target=/eval/home/.ssh,readonly",
        ssh.path().display()
    );
    let refused = docker(&["--mount".into(), mount]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).starts_with("preflight: refused: "));

    // A forbidden variable: refused, naming it and never its value.
    let refused = docker(&["-e".into(), "GH_TOKEN=hunter2".into()]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).contains("GH_TOKEN"));
    assert!(!stdout(&refused).contains("hunter2"));

    // The host's Docker socket: refused.
    let socket = "type=bind,source=/var/run/docker.sock,target=/var/run/docker.sock";
    let refused = docker(&["--mount".into(), socket.into()]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).starts_with("preflight: refused: "));

    // Running as root, whatever was dropped: refused.
    let refused = docker(&["--user".into(), "0:0".into()]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).contains("running as root"));
}

/// Opt-in, like the test above. AC 68: what a non-root process cannot see in `CapEff` is caught by
/// the capability bounding set, process 1 and the network. AC 69: another account's key.
#[test]
fn the_built_image_refuses_extra_privileges_and_provider_variables() {
    let Some(engine) = Engine::from_env() else {
        return;
    };
    let docker = |extra: &[String]| engine.docker(extra);
    for (extra, finding) in [
        (&["--privileged"][..], "capability bounding set not empty"),
        (
            &["--cap-add", "SYS_ADMIN"],
            "capability bounding set not empty",
        ),
        (&["--pid", "host"], "not under docker-init"),
        (&["--network", "host"], "host network visible"),
    ] {
        let extra: Vec<String> = extra.iter().map(|a| (*a).to_owned()).collect();
        let refused = docker(&extra);
        assert_eq!(refused.status.code(), Some(3), "{extra:?}: {refused:?}");
        assert!(stdout(&refused).contains(finding), "{extra:?}");
    }

    // AC 69: another account's key, named and never shown.
    let refused = docker(&["-e".into(), "ANTHROPIC_API_KEY=hunter2".into()]);
    assert_eq!(refused.status.code(), Some(3));
    assert!(stdout(&refused).contains("ANTHROPIC_API_KEY"));
    assert!(!stdout(&refused).contains("hunter2"));
}

/// Opt-in, like the tests above. D75: with the role settings the eval container installs, Claude
/// Code starts without its OS sandbox (which needs namespaces the container forbids) and gets as
/// far as the login, which fails without a token. It never calls the Anthropic API.
#[test]
fn claude_code_gets_past_the_sandbox_check_with_the_eval_settings() {
    use fogon_claude_code::{ClaudeInstallRenderer, install_from_source};
    use fogon_core::evals::application::InstallRenderer;
    use fogon_core::factory::application::{BrigadePack, role_policy};
    use fogon_core::factory::domain::{Role, StackCommands};

    let Some(engine) = Engine::from_env() else {
        return;
    };
    let doc = fogon_yaml::EmbeddedBrigadePack
        .role(Role::Developer)
        .unwrap();
    let policy = role_policy(Role::Developer, &doc.permissions, &StackCommands::default());
    let renderer = ClaudeInstallRenderer::new(vec![policy], "/opt/fogon/bin/fogon", true);
    let config = engine.root.path().join("config");
    std::fs::create_dir_all(&config).unwrap();
    let source = renderer.source("developer").unwrap();
    install_from_source("developer", &source, "/opt/fogon/bin/fogon", &config).unwrap();

    let mut args: Vec<String> = [
        "run",
        "--rm",
        "--init",
        "--user",
        &engine.user,
        "--read-only",
        "--tmpfs",
        "/tmp:rw,nosuid,nodev,size=512m",
        "--cap-drop",
        "ALL",
        "--security-opt",
        "no-new-privileges",
        "-e",
        "HOME=/eval/home",
        "-e",
        "CLAUDE_CONFIG_DIR=/eval/config/roles/developer/claude",
        "--workdir",
        "/eval/run",
        "--entrypoint",
        "/usr/local/bin/claude",
        "--mount",
    ]
    .map(String::from)
    .into();
    args.push(format!(
        "type=bind,source={},target=/eval",
        engine.root.path().display()
    ));
    args.extend([
        engine.image.clone(),
        "-p".into(),
        "hello".into(),
        "--output-format".into(),
        "stream-json".into(),
        "--verbose".into(),
    ]);
    let output = Command::new("docker").args(args).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !text.contains("without a working sandbox"),
        "the sandbox check still refuses: {text}"
    );
    // No token: the next thing in line is the login, which is not an API call.
    assert!(text.contains("authentication_failed"), "{text}");
}

/// Opt-in, like the tests above. FOGO-65 G6: `container-turn --grader` with the grader's real
/// settings, mount and arguments and no token gets past the preflight and the grader config check
/// and is refused at the login probe. An extra file in `config/` is refused at the config check.
/// It never calls the Anthropic API.
#[test]
fn the_grader_mode_checks_its_mount_and_is_refused_at_the_login_probe() {
    use fogon_core::evals::application::ProseGrader;

    let Some(engine) = Engine::from_env() else {
        return;
    };
    let grader = fogon_claude_code::ClaudeCodeGrader;
    let mount = tempfile::tempdir_in(&engine.home).unwrap();
    let claude = mount.path().join(fogon_evals::GRADER_CONFIG_DIR);
    for dir in [
        claude.clone(),
        mount.path().join("run"),
        mount.path().join("tmp"),
    ] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(claude.join("settings.json"), grader.settings()).unwrap();

    let run = || {
        let mut args: Vec<String> = [
            "run",
            "--rm",
            "--init",
            "--user",
            &engine.user,
            "--read-only",
            "--tmpfs",
            "/tmp:rw,nosuid,nodev,size=512m",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "-e",
            "HOME=/eval/home",
            "-e",
            "CLAUDE_CONFIG_DIR=/eval/config/grader/claude",
            "-e",
            "TMPDIR=/eval/tmp",
            "--workdir",
            "/eval/run",
            "--mount",
        ]
        .map(String::from)
        .into();
        args.push(format!(
            "type=bind,source={},target=/eval",
            mount.path().display()
        ));
        args.push(engine.image.clone());
        args.extend(grader.grader_args("hello", "claude-sonnet-5-5"));
        Command::new("docker").args(args).output().unwrap()
    };

    // The exact mount: past the grader config check, refused at the login (no token).
    let refused = run();
    assert_eq!(refused.status.code(), Some(3), "{refused:?}");
    assert!(
        stdout(&refused).contains("not logged in with the stored token"),
        "{refused:?}"
    );

    // Anything else in `config/`: refused at the config check, before the login.
    std::fs::write(mount.path().join("config/extra"), "x").unwrap();
    let refused = run();
    assert_eq!(refused.status.code(), Some(3), "{refused:?}");
    assert!(stdout(&refused).contains("grader config"), "{refused:?}");
}
