//! The `host` launcher with real processes (`sh` stands in for the agent).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use fogon_core::work::runtime::{Invocation, Launcher, Process};
use fogon_launcher::HostLauncher;

fn sh(script: &str, env: &[(&str, &str)], stdin: Option<&str>) -> Invocation {
    Invocation {
        program: "sh".to_owned(),
        args: vec!["-c".to_owned(), script.to_owned()],
        env: env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect::<BTreeMap<_, _>>(),
        cwd: std::env::temp_dir(),
        stdin: stdin.map(str::to_owned),
    }
}

async fn lines(process: &mut Box<dyn Process>) -> Vec<String> {
    let mut out = Vec::new();
    while let Some(line) = process.next_line().await {
        out.push(line);
    }
    out
}

#[tokio::test]
async fn it_yields_the_lines_then_the_exit_code_and_the_stderr_tail() {
    let mut process = HostLauncher::default()
        .launch(&sh("echo one; echo two; echo oops >&2; exit 3", &[], None))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["one", "two"]);
    let exit = process.wait().await;
    assert_eq!(exit.code, Some(3));
    assert_eq!(exit.stderr_tail.trim(), "oops");
}

#[tokio::test]
async fn the_prompt_goes_in_on_stdin() {
    let mut process = HostLauncher::default()
        .launch(&sh("cat", &[], Some("hello\nthere\n")))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["hello", "there"]);
    assert!(process.wait().await.success());
}

#[tokio::test]
async fn the_agent_only_sees_the_invocation_env_and_the_inherited_names() {
    let launcher = HostLauncher {
        pass_env: vec!["FOGON_TEST_PASSED".to_owned()],
        ..HostLauncher::default()
    };
    // Whatever the parent process has, the agent only gets the inherited names and the run's own.
    let mut process = launcher
        .launch(&sh(
            "env | sed 's/=.*//' | sort",
            &[("FOGON_RUN_ID", "run-1")],
            None,
        ))
        .await
        .unwrap();
    let names = lines(&mut process).await;
    assert!(names.contains(&"FOGON_RUN_ID".to_owned()), "{names:?}");
    assert!(
        names.iter().all(|name| name == "PATH"
            || name == "HOME"
            || name == "LANG"
            || name == "TMPDIR"
            || name == "PWD"
            || name == "SHLVL"
            || name == "_"
            || name == "OLDPWD"
            || name.starts_with("FOGON_")),
        "an unexpected variable reached the agent: {names:?}"
    );
    assert!(!names.iter().any(|name| name.starts_with("MULTICA_")));
}

#[tokio::test]
async fn a_stop_ends_the_agent_and_what_it_started_after_the_grace() {
    let dir = tempfile::tempdir().unwrap();
    let marker = dir.path().join("child-alive");
    // The agent ignores SIGTERM and starts a child; only SIGKILL to the group ends both.
    let script = format!(
        "trap '' TERM; (sleep 30; touch {}) & echo started; wait",
        marker.display()
    );
    let mut process = HostLauncher::default()
        .launch(&sh(&script, &[], None))
        .await
        .unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("started"));
    let canceller = process.canceller();
    let began = Instant::now();
    canceller.terminate(Duration::from_millis(300)).await;
    assert!(
        began.elapsed() >= Duration::from_millis(300),
        "it waited the grace"
    );
    assert!(began.elapsed() < Duration::from_secs(10));
    let exit = process.wait().await;
    assert_ne!(exit.code, Some(0));
    assert_eq!(process.next_line().await, None);
}

#[tokio::test]
async fn a_stop_that_the_agent_honours_does_not_wait_the_whole_grace() {
    let mut process = HostLauncher::default()
        .launch(&sh("echo up; sleep 30", &[], None))
        .await
        .unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    let began = Instant::now();
    process.canceller().terminate(Duration::from_secs(10)).await;
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_ne!(process.wait().await.code, Some(0));
}

#[tokio::test]
async fn a_zero_grace_kills_at_once() {
    let mut process = HostLauncher::default()
        .launch(&sh("trap '' TERM; echo up; sleep 30", &[], None))
        .await
        .unwrap();
    assert_eq!(process.next_line().await.as_deref(), Some("up"));
    let began = Instant::now();
    process.canceller().terminate(Duration::ZERO).await;
    assert!(began.elapsed() < Duration::from_secs(5));
}

#[tokio::test]
async fn a_program_that_does_not_exist_is_a_launch_error() {
    let mut invocation = sh("", &[], None);
    invocation.program = "/nonexistent/fogon-agent".to_owned();
    let error = HostLauncher::default().launch(&invocation).await.err();
    assert!(error.is_some());
}

#[tokio::test]
async fn a_dropped_read_loses_no_line() {
    let mut process = HostLauncher::default()
        .launch(&sh("sleep 0.2; echo late", &[], None))
        .await
        .unwrap();
    let early = tokio::time::timeout(Duration::from_millis(20), process.next_line()).await;
    assert!(early.is_err(), "nothing yet");
    assert_eq!(process.next_line().await.as_deref(), Some("late"));
}

fn bypass(program: &str) -> fogon_core::work::runtime::Invocation {
    let mut invocation = sh("echo ran", &[], None);
    program.clone_into(&mut invocation.program);
    invocation.args = vec![
        "--permission-mode".to_owned(),
        "bypassPermissions".to_owned(),
    ];
    invocation
}

/// The host launcher runs a process of the user with no isolation: a provider told to bypass its
/// permissions must never be the real one, unless the developer says so by name.
#[tokio::test]
async fn the_host_never_runs_a_real_provider_with_bypassed_permissions() {
    let dir = tempfile::tempdir().unwrap();
    // A stand-in that is not the emulator: it would run, so only the launcher can refuse it.
    let real = dir.path().join("claude");
    std::fs::write(&real, "#!/bin/sh\necho ran\n").unwrap();
    std::fs::set_permissions(&real, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let refused = HostLauncher::default()
        .launch(&bypass(real.to_str().unwrap()))
        .await
        .err()
        .expect("refused");
    assert!(refused.0.contains("bypassPermissions"), "{}", refused.0);
    // The same launcher with the explicit development flag runs it.
    let allowed = HostLauncher {
        allow_real_provider: true,
        ..HostLauncher::default()
    };
    let mut process = allowed
        .launch(&bypass(real.to_str().unwrap()))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["ran"]);
    // And the emulator, even called `claude` through a link, runs with the default launcher.
    let emulator = dir.path().join("fogon-provider-emulator");
    std::fs::write(&emulator, "#!/bin/sh\necho emulated\n").unwrap();
    std::fs::set_permissions(
        &emulator,
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    let link = dir.path().join("claude-link");
    std::os::unix::fs::symlink(&emulator, &link).unwrap();
    let mut process = HostLauncher::default()
        .launch(&bypass(link.to_str().unwrap()))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["emulated"]);
    // A turn that does not bypass permissions is not touched by the rule.
    let mut process = HostLauncher::default()
        .launch(&sh("echo plain", &[], None))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["plain"]);
}
