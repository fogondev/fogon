//! The adapter against a fake `docker` client: the flags it builds, what it passes to the client's
//! environment, and how it reads the client's answers.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use fogon_core::evals::application::{ContainerEngine, EngineStatus};
use fogon_core::evals::domain::ContainerSpec;
use fogon_core::shared::domain::Secret;
use fogon_docker::{DockerEngine, run_args};

/// A `docker` that logs its arguments and answers by sub-command.
fn fake_docker(dir: &Path, script: &str) -> DockerEngine {
    let path = dir.join("docker");
    std::fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    DockerEngine::new(path)
}

fn spec() -> ContainerSpec {
    ContainerSpec::new(
        "fogon-eval-1",
        "fogon-eval:abc",
        (501, 20),
        "/home/a/run",
        &["--preflight-only"],
    )
    .unwrap()
}

#[test]
fn the_run_flags_are_exactly_the_confinement_of_the_spec() {
    let args = run_args(&spec().with_token());
    let joined = args.join(" ");
    for flag in [
        "run --rm --init --name fogon-eval-1",
        "--user 501:20",
        "--read-only",
        "--tmpfs /tmp:rw,nosuid,nodev,size=512m",
        "--cap-drop ALL",
        "--security-opt no-new-privileges",
        "--pids-limit 512",
        "--memory 4g",
        "--cpus 2",
        "--workdir /eval/run",
        "-e CLAUDE_CODE_OAUTH_TOKEN fogon-eval:abc --preflight-only",
    ] {
        assert!(joined.contains(flag), "{flag} in {joined}");
    }
    // One bind mount, to /eval; nothing that widens the container.
    assert_eq!(
        args.iter().filter(|a| a.starts_with("type=bind")).count(),
        1
    );
    assert!(joined.contains("--mount type=bind,source=/home/a/run,target=/eval"));
    for forbidden in [
        "-v",
        "--volume",
        "--privileged",
        "--network",
        "--device",
        "-p",
        "--publish",
    ] {
        assert!(!args.iter().any(|a| a == forbidden), "{forbidden}");
    }
    // The token variable is by name only: no `=` after it.
    assert!(args.iter().any(|a| a == "CLAUDE_CODE_OAUTH_TOKEN"));
    assert!(!joined.contains("CLAUDE_CODE_OAUTH_TOKEN="));
    assert!(!run_args(&spec()).iter().any(|a| a.contains("OAUTH")));
}

#[test]
fn the_token_is_in_the_clients_environment_only_and_the_rest_is_cleared() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let engine = fake_docker(
        dir.path(),
        &format!(
            "echo \"$@\" > {log}; echo \"token=$CLAUDE_CODE_OAUTH_TOKEN other=$SOME_SECRET\" >> {log}; echo preflight: ok",
            log = log.display()
        ),
    );
    // SAFETY-free: the variable is only read by the child if it were passed.
    let mut lines = Vec::new();
    let code = engine
        .run(
            &spec().with_token(),
            Some(&Secret::new("sk-ant-oat01-DUMMY")),
            &mut |l| lines.push(l.to_owned()),
        )
        .unwrap();
    assert_eq!(code, 0);
    assert_eq!(lines, ["preflight: ok"]);
    let logged = std::fs::read_to_string(&log).unwrap();
    assert!(
        logged.contains("token=sk-ant-oat01-DUMMY other=\n"),
        "{logged}"
    );
    assert!(!logged.lines().next().unwrap().contains("DUMMY"));
    // Without the flag in the spec, the token is not passed even when given.
    engine
        .run(
            &spec(),
            Some(&Secret::new("sk-ant-oat01-DUMMY")),
            &mut |_| {},
        )
        .unwrap();
    assert!(
        std::fs::read_to_string(&log)
            .unwrap()
            .contains("token= other=")
    );
}

#[test]
fn it_reads_the_engine_status_the_image_listing_and_a_failed_build() {
    let dir = tempfile::tempdir().unwrap();
    let engine = fake_docker(
        dir.path(),
        r#"case "$1" in
  version) echo 29.5.2 ;;
  context) if [ "$2" = show ]; then echo colima; else echo unix:///x/docker.sock; fi ;;
  image) if [ "$2" = inspect ]; then [ "$5" = "fogon-eval:abc" ] || exit 1; else echo fogon-eval:abc; echo fogon-eval:old; fi ;;
  build) echo "step 1"; echo "no space left" >&2; exit 1 ;;
esac"#,
    );
    match engine.status() {
        EngineStatus::Running {
            server_version,
            context,
            endpoint,
        } => {
            assert_eq!(
                (server_version.as_str(), context.as_str()),
                ("29.5.2", "colima")
            );
            assert!(endpoint.starts_with("unix://") || std::env::var("DOCKER_HOST").is_ok());
        }
        other => panic!("{other:?}"),
    }
    assert!(engine.image_present("fogon-eval:abc").unwrap());
    assert!(!engine.image_present("fogon-eval:zzz").unwrap());
    assert_eq!(
        engine.images("fogon-eval").unwrap(),
        ["fogon-eval:abc", "fogon-eval:old"]
    );
    let mut shown = Vec::new();
    let error = engine
        .build(
            "fogon-eval:abc",
            "evals/harness/Dockerfile",
            ".",
            &mut |l| shown.push(l.to_owned()),
        )
        .unwrap_err();
    assert_eq!(shown, ["step 1", "no space left"]);
    assert!(error.0.contains("exited 1") && error.0.contains("no space left"));
}

#[test]
fn a_missing_client_and_a_stopped_engine_are_told_apart() {
    let nowhere = DockerEngine::new("/nonexistent/docker");
    assert_eq!(nowhere.status(), EngineStatus::NotFound);
    let dir = tempfile::tempdir().unwrap();
    let stopped = fake_docker(
        dir.path(),
        "echo 'Cannot connect to the Docker daemon' >&2; exit 1",
    );
    assert_eq!(stopped.status(), EngineStatus::NotRunning);
}

#[test]
fn kill_runs_docker_kill_by_name_and_a_missing_container_is_not_an_error() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("log");
    let engine = fake_docker(
        dir.path(),
        &format!("echo \"$@\" >> {}; exit 1", log.display()),
    );
    engine.kill("fogon-eval-r-1");
    assert_eq!(
        std::fs::read_to_string(&log).unwrap(),
        "kill fogon-eval-r-1\n"
    );
}

#[test]
fn run_passes_each_line_and_returns_the_exit_code_of_the_client() {
    let dir = tempfile::tempdir().unwrap();
    let engine = fake_docker(dir.path(), "printf 'one\\r\\ntwo\\nlast'; exit 3");
    let mut lines = Vec::new();
    let code = engine
        .run(&spec(), None, &mut |l| lines.push(l.to_owned()))
        .unwrap();
    assert_eq!(code, 3);
    assert_eq!(lines, ["one", "two", "last"]);
}

#[test]
fn a_line_longer_than_the_limit_is_cut_so_memory_stays_bounded() {
    let dir = tempfile::tempdir().unwrap();
    let too_long = fogon_core::evals::domain::MAX_LINE_BYTES * 3;
    let engine = fake_docker(
        dir.path(),
        &format!("head -c {too_long} /dev/zero | tr '\\0' x; echo; echo after"),
    );
    let mut lens = Vec::new();
    engine
        .run(&spec(), None, &mut |l| lens.push(l.len()))
        .unwrap();
    assert_eq!(
        lens,
        [fogon_core::evals::domain::MAX_LINE_BYTES + 1, "after".len()]
    );
}

/// Runs a client that never ends on its own and signals it until `run` returns; the code `run`
/// gave back (-1: killed by a signal).
fn stop_a_stuck_client(signal: fogon_core::evals::application::ClientSignal) -> i32 {
    let dir = tempfile::tempdir().unwrap();
    let engine = fake_docker(dir.path(), "exec sleep 60");
    let running = engine.clone();
    let client = std::thread::spawn(move || running.run(&spec(), None, &mut |_| {}));
    // The client registers itself shortly after it starts: a signal before that finds nothing.
    for _ in 0..400 {
        engine.stop_client("fogon-eval-1", signal);
        if client.is_finished() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    assert!(client.is_finished(), "the client was not stopped");
    client.join().unwrap().unwrap()
}

#[test]
fn a_stuck_client_is_stopped_by_sigterm_and_by_sigkill() {
    // AC 70 (S1, D1): no `unsafe`, no new dependency.
    use fogon_core::evals::application::ClientSignal;
    assert_eq!(stop_a_stuck_client(ClientSignal::Terminate), -1);
    assert_eq!(stop_a_stuck_client(ClientSignal::Kill), -1);
}

#[test]
fn signalling_a_client_that_is_not_running_does_nothing() {
    use fogon_core::evals::application::ClientSignal;
    let dir = tempfile::tempdir().unwrap();
    let engine = fake_docker(dir.path(), "exit 0");
    engine.stop_client("fogon-eval-nothing", ClientSignal::Kill);
    engine.run(&spec(), None, &mut |_| {}).unwrap();
    // Reaped: the registry no longer holds it, so its pid is never signalled.
    engine.stop_client("fogon-eval-1", ClientSignal::Terminate);
}
