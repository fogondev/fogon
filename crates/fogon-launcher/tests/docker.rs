//! The `docker` launcher: the argv of a launch (pure, every hardening flag pinned) and the launch
//! itself against a fake `docker` (cancel, exit code, lines, env file).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use fogon_core::work::runtime::{Invocation, Launcher};
use fogon_launcher::DockerLauncher;

fn launcher(dir: &Path) -> DockerLauncher {
    let mut launcher = DockerLauncher::new("fogon-agent:test", dir.join("exec-env"), dir);
    launcher.pass_env = vec!["CLAUDE_CODE_OAUTH_TOKEN".to_owned()];
    launcher
}

fn invocation() -> Invocation {
    Invocation {
        program: "claude".to_owned(),
        args: vec!["-p".to_owned(), "--resume".to_owned(), "abc".to_owned()],
        env: BTreeMap::from([
            ("FOGON_RUN_ID".to_owned(), "run-7".to_owned()),
            ("FOGON_TICKET".to_owned(), "FOGO-3".to_owned()),
            (
                "FOGON_GATEWAY_URL".to_owned(),
                "http://host.docker.internal:4000".to_owned(),
            ),
            ("FOGON_RUN_SECRET".to_owned(), "s3cret-value".to_owned()),
        ]),
        cwd: PathBuf::from("/work/fogon/FOGO-3"),
        stdin: Some("prompt".to_owned()),
    }
}

fn plan(launcher: &DockerLauncher, invocation: &Invocation) -> fogon_launcher::docker::DockerPlan {
    launcher
        .plan(
            invocation,
            &|name| (name == "CLAUDE_CODE_OAUTH_TOKEN").then(|| "tok-value".to_owned()),
            "fallback",
        )
        .unwrap()
}

/// The value that follows `flag` in the arguments.
fn after<'a>(args: &'a [String], flag: &str) -> Vec<&'a str> {
    args.windows(2)
        .filter(|pair| pair[0] == flag)
        .map(|pair| pair[1].as_str())
        .collect()
}

#[test]
fn the_container_is_hardened_with_every_flag_the_design_names() {
    let dir = PathBuf::from("/h");
    let plan = plan(&launcher(&dir), &invocation());
    let args = &plan.args;
    assert_eq!(args[0], "run");
    for flag in ["--rm", "--init", "--read-only"] {
        assert!(args.iter().any(|a| a == flag), "{flag} missing: {args:?}");
    }
    assert_eq!(after(args, "--cap-drop"), ["ALL"]);
    assert_eq!(after(args, "--security-opt"), ["no-new-privileges"]);
    assert_eq!(after(args, "--pids-limit"), ["512"]);
    assert_eq!(after(args, "--cpus"), ["2"]);
    assert_eq!(after(args, "--memory"), ["4g"]);
    assert_eq!(after(args, "--memory-swap"), ["4g"]);
    assert_eq!(after(args, "--network"), ["bridge"]);
    let tmpfs = after(args, "--tmpfs");
    assert!(tmpfs.iter().any(|t| t.starts_with("/tmp:rw,")), "{tmpfs:?}");
    assert!(
        tmpfs.iter().any(|t| t.starts_with("/home/agent:rw,")),
        "{tmpfs:?}"
    );
}

#[test]
fn nothing_widens_the_container() {
    let dir = PathBuf::from("/h");
    let joined = plan(&launcher(&dir), &invocation()).args.join(" ");
    for banned in [
        "docker.sock",
        "--privileged",
        "--cap-add",
        "--network host",
        "--pid host",
        "--ipc host",
        "--userns host",
        "seccomp=unconfined",
        "apparmor=unconfined",
        "--device",
    ] {
        assert!(!joined.contains(banned), "{banned} in {joined}");
    }
}

#[test]
fn the_only_mounts_are_the_ticket_workspace_and_the_provider_login_volume() {
    let dir = PathBuf::from("/h");
    let plan = plan(&launcher(&dir), &invocation());
    let mounts = after(&plan.args, "--mount");
    assert_eq!(
        mounts,
        [
            "type=volume,src=fogon-agent-login,dst=/home/agent/.claude",
            "type=bind,src=/work/fogon/FOGO-3,dst=/work/fogon/FOGO-3",
        ]
    );
    assert_eq!(after(&plan.args, "-v"), Vec::<&str>::new());
    assert_eq!(after(&plan.args, "--volume"), Vec::<&str>::new());
    assert_eq!(after(&plan.args, "-w"), ["/work/fogon/FOGO-3"]);
}

#[test]
fn the_gateway_of_the_host_is_reachable_by_name_on_every_platform() {
    let plan = plan(&launcher(&PathBuf::from("/h")), &invocation());
    assert_eq!(
        after(&plan.args, "--add-host"),
        ["host.docker.internal:host-gateway"]
    );
}

#[test]
fn the_environment_is_the_allowlist_and_travels_in_a_file_never_on_the_command_line() {
    let dir = PathBuf::from("/h");
    let plan = plan(&launcher(&dir), &invocation());
    let mut names = plan.env.names();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "CLAUDE_CODE_OAUTH_TOKEN",
            "FOGON_GATEWAY_URL",
            "FOGON_RUN_ID",
            "FOGON_RUN_SECRET",
            "FOGON_TICKET",
            "HOME"
        ]
    );
    assert_eq!(after(&plan.args, "--env-file"), ["/h/exec-env/run-7.env"]);
    let joined = plan.args.join(" ");
    for secret in ["s3cret-value", "tok-value"] {
        assert!(!joined.contains(secret), "a secret is on the command line");
    }
    assert!(!format!("{plan:?}").contains("s3cret-value"));
    assert_eq!(after(&plan.args, "-e"), Vec::<&str>::new());
    assert_eq!(after(&plan.args, "--env"), Vec::<&str>::new());
}

#[test]
fn the_program_follows_the_image_and_stdin_asks_for_an_interactive_client() {
    let plan = plan(&launcher(&PathBuf::from("/h")), &invocation());
    let args = &plan.args;
    let at = args.iter().position(|a| a == "fogon-agent:test").unwrap();
    assert_eq!(args[at + 1..], ["claude", "-p", "--resume", "abc"]);
    assert!(args[..at].iter().any(|a| a == "-i"));
    let mut quiet = invocation();
    quiet.stdin = None;
    let plan = self::plan(&launcher(&PathBuf::from("/h")), &quiet);
    assert!(!plan.args.iter().any(|a| a == "-i"));
}

#[test]
fn the_container_is_named_after_the_run_and_labelled() {
    let plan = plan(&launcher(&PathBuf::from("/h")), &invocation());
    assert_eq!(plan.container, "fogon-run-run-7");
    assert_eq!(after(&plan.args, "--name"), ["fogon-run-run-7"]);
    assert_eq!(after(&plan.args, "--label"), ["dev.fogon.run=run-7"]);
}

#[test]
fn the_user_the_runtime_and_the_limits_follow_the_configuration() {
    let mut custom = launcher(&PathBuf::from("/h"));
    custom.runtime = Some("runsc".to_owned());
    custom.user = Some("1001:1001".to_owned());
    custom.network = "fogon-egress".to_owned();
    custom.cpus = "1.5".to_owned();
    custom.memory = "2g".to_owned();
    custom.pids_limit = 64;
    let plan = plan(&custom, &invocation());
    assert_eq!(after(&plan.args, "--runtime"), ["runsc"]);
    assert_eq!(after(&plan.args, "--user"), ["1001:1001"]);
    assert_eq!(after(&plan.args, "--network"), ["fogon-egress"]);
    assert_eq!(after(&plan.args, "--cpus"), ["1.5"]);
    assert_eq!(after(&plan.args, "--memory"), ["2g"]);
    assert_eq!(after(&plan.args, "--pids-limit"), ["64"]);
    // The home tmpfs belongs to the configured user, so it can write there.
    assert!(
        after(&plan.args, "--tmpfs")
            .iter()
            .any(|t| t.starts_with("/home/agent:") && t.contains("uid=1001,gid=1001"))
    );
    let default = self::plan(&launcher(&PathBuf::from("/h")), &invocation());
    assert_eq!(after(&default.args, "--runtime"), Vec::<&str>::new());
    assert_eq!(after(&default.args, "--user"), Vec::<&str>::new());
}

#[test]
fn a_workspace_that_cannot_be_mounted_safely_is_refused() {
    let dir = PathBuf::from("/h");
    for cwd in [
        "relative/dir",
        "/work/a,b",
        "/work/a\nb",
        "/var/run/docker.sock",
    ] {
        let mut bad = invocation();
        bad.cwd = PathBuf::from(cwd);
        assert!(
            launcher(&dir).plan(&bad, &|_| None, "f").is_err(),
            "{cwd:?} was accepted"
        );
    }
}

#[test]
fn a_value_with_a_line_break_cannot_go_in_the_env_file() {
    let mut bad = invocation();
    bad.env.insert("FOGON_X".to_owned(), "a\nb".to_owned());
    assert!(
        launcher(&PathBuf::from("/h"))
            .plan(&bad, &|_| None, "f")
            .is_err()
    );
}

// ---- the launch against a fake docker

/// A `docker` that logs its arguments; `run` prints two lines and waits for a kill.
fn fake_docker(dir: &Path, run_body: &str) -> PathBuf {
    let path = dir.join("docker");
    let log = dir.join("docker.log");
    std::fs::write(
        &path,
        format!(
            "#!/bin/sh\necho \"$@\" >> {log}\ncase \"$1\" in\n  run) {run_body} ;;\n  *) exit 0 ;;\nesac\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

fn fake_launcher(dir: &Path, run_body: &str) -> DockerLauncher {
    let mut launcher = launcher(dir);
    launcher.program = fake_docker(dir, run_body).display().to_string();
    launcher
}

fn tmp_invocation(dir: &Path) -> Invocation {
    let mut invocation = invocation();
    dir.clone_into(&mut invocation.cwd);
    invocation
}

fn log(dir: &Path) -> Vec<String> {
    std::fs::read_to_string(dir.join("docker.log"))
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect()
}

#[tokio::test]
async fn the_lines_the_exit_code_and_the_stderr_tail_come_from_docker_run() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(dir.path(), "echo one; echo two; echo oops >&2; exit 3");
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    let mut lines = Vec::new();
    while let Some(line) = process.next_line().await {
        lines.push(line);
    }
    assert_eq!(lines, ["one", "two"]);
    let exit = process.wait().await;
    assert_eq!(exit.code, Some(3));
    assert_eq!(exit.stderr_tail.trim(), "oops");
    // The env file lived as long as the run and is gone with it.
    assert!(
        std::fs::read_dir(dir.path().join("exec-env"))
            .unwrap()
            .next()
            .is_none()
    );
}

#[tokio::test]
async fn a_stop_that_the_agent_honours_is_a_term_signal_to_the_container() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(
        dir.path(),
        "echo up; trap 'exit 143' TERM; while :; do sleep 0.05; done",
    );
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    // The fake `docker kill` cannot reach the fake `run`: it ends with the client's group instead.
    let began = Instant::now();
    process.canceller().terminate(Duration::from_secs(5)).await;
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_ne!(process.wait().await.code, Some(0));
    let calls = log(dir.path());
    assert!(
        calls
            .iter()
            .any(|c| c == "kill --signal TERM fogon-run-run-7"),
        "{calls:?}"
    );
}

#[tokio::test]
async fn a_stop_that_is_ignored_is_a_kill_and_a_removal_after_the_grace() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(
        dir.path(),
        "trap '' TERM; echo up; while :; do sleep 0.05; done",
    );
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    let began = Instant::now();
    process
        .canceller()
        .terminate(Duration::from_millis(300))
        .await;
    assert!(
        began.elapsed() >= Duration::from_millis(300),
        "the grace was waited"
    );
    assert!(began.elapsed() < Duration::from_secs(10));
    assert_ne!(process.wait().await.code, Some(0));
    let calls = log(dir.path());
    assert!(
        calls.iter().any(|c| c == "kill fogon-run-run-7"),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c == "rm -f fogon-run-run-7"),
        "{calls:?}"
    );
}

#[tokio::test]
async fn a_zero_grace_kills_at_once() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(
        dir.path(),
        "trap '' TERM; echo up; while :; do sleep 0.05; done",
    );
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    process.canceller().terminate(Duration::ZERO).await;
    let calls = log(dir.path());
    assert!(
        !calls.iter().any(|c| c.starts_with("kill --signal TERM")),
        "{calls:?}"
    );
    assert!(
        calls.iter().any(|c| c == "kill fogon-run-run-7"),
        "{calls:?}"
    );
}

#[tokio::test]
async fn a_leftover_container_of_the_same_run_is_removed_before_the_launch() {
    let dir = tempfile::tempdir().unwrap();
    let launcher = fake_launcher(dir.path(), "exit 0");
    let mut process = launcher.launch(&tmp_invocation(dir.path())).await.unwrap();
    process.wait().await;
    let calls = log(dir.path());
    assert_eq!(calls[0], "rm -f fogon-run-run-7", "{calls:?}");
    assert!(calls[1].starts_with("run "), "{calls:?}");
}

#[tokio::test]
async fn a_missing_docker_is_a_launch_error() {
    let dir = tempfile::tempdir().unwrap();
    let mut launcher = launcher(dir.path());
    launcher.program = "/nonexistent/docker".to_owned();
    assert!(launcher.launch(&tmp_invocation(dir.path())).await.is_err());
}
