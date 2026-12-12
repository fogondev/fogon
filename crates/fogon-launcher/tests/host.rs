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
        files: Vec::new(),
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

fn script(path: &std::path::Path, body: &str) {
    std::fs::write(path, body).unwrap();
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
}

fn with_args(program: &str, args: &[&str]) -> Invocation {
    let mut invocation = sh("echo ran", &[], None);
    program.clone_into(&mut invocation.program);
    invocation.args = args.iter().map(|a| (*a).to_owned()).collect();
    invocation
}

/// Every way the provider CLI accepts to skip its permission prompts is refused for a real
/// provider on the host, and allowed for the emulator or with the development switch.
#[tokio::test]
async fn every_spelling_of_a_permission_bypass_is_refused_for_a_real_provider() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("claude");
    script(&real, "#!/bin/sh\necho ran\n");
    let emulator = dir.path().join("fogon-provider-emulator");
    script(&emulator, "#!/bin/sh\necho emulated\n");
    let settings_file = dir.path().join("settings.json");
    std::fs::write(
        &settings_file,
        r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
    )
    .unwrap();
    let inline = r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#;
    let file = settings_file.to_str().unwrap();
    let inline_eq = format!("--settings={inline}");
    let file_eq = format!("--settings={file}");
    let forms: Vec<Vec<&str>> = vec![
        vec!["--permission-mode=bypassPermissions"],
        vec!["--permission-mode=BypassPermissions"],
        vec!["--permission-mode", "BYPASSPERMISSIONS"],
        vec!["--allow-dangerously-skip-permissions"],
        vec!["--dangerously-skip-permissions"],
        vec!["--settings", inline],
        vec![&inline_eq],
        vec!["--settings", file],
        vec![&file_eq],
    ];
    for args in forms {
        let refused = HostLauncher::default()
            .launch(&with_args(real.to_str().unwrap(), &args))
            .await
            .err()
            .unwrap_or_else(|| panic!("{args:?} should be refused"));
        assert!(refused.0.contains("bypassPermissions"), "{}", refused.0);
        let allowed = HostLauncher {
            allow_real_provider: true,
            ..HostLauncher::default()
        };
        let mut process = allowed
            .launch(&with_args(real.to_str().unwrap(), &args))
            .await
            .unwrap();
        assert_eq!(lines(&mut process).await, vec!["ran"], "{args:?}");
        let mut process = HostLauncher::default()
            .launch(&with_args(emulator.to_str().unwrap(), &args))
            .await
            .unwrap();
        assert_eq!(lines(&mut process).await, vec!["emulated"], "{args:?}");
    }
    // Settings that do not bypass, and a plain permission mode, are not touched.
    let mut process = HostLauncher::default()
        .launch(&with_args(
            real.to_str().unwrap(),
            &[
                "--settings",
                r#"{"permissions":{"defaultMode":"default"}}"#,
                "--permission-mode=plan",
            ],
        ))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["ran"]);
}

/// The check resolves the program as the launch will: with the PATH the agent gets, not the
/// launcher's own. A fake emulator earlier in the launcher's lookup must not vouch for a real
/// `claude` the agent's PATH finds.
#[tokio::test]
async fn the_emulator_check_resolves_the_program_like_the_launch_does() {
    let fake = tempfile::tempdir().unwrap();
    let real = tempfile::tempdir().unwrap();
    let emulator = fake.path().join("fogon-provider-emulator");
    script(&emulator, "#!/bin/sh\necho emulated\n");
    std::os::unix::fs::symlink(&emulator, fake.path().join("claude")).unwrap();
    script(&real.path().join("claude"), "#!/bin/sh\necho ran\n");
    let launcher = HostLauncher {
        path_prefix: vec![fake.path().to_path_buf()],
        // The agent's PATH is only the real directory: that is where `claude` runs from.
        extra_env: vec![(
            "PATH".to_owned(),
            format!("{}:/usr/bin:/bin", real.path().display()),
        )],
        ..HostLauncher::default()
    };
    let refused = launcher
        .launch(&with_args(
            "claude",
            &["--permission-mode=bypassPermissions"],
        ))
        .await
        .err()
        .expect("the real claude is refused");
    assert!(refused.0.contains("bypassPermissions"), "{}", refused.0);
    // The same name that does resolve to the emulator runs.
    let launcher = HostLauncher {
        path_prefix: vec![fake.path().to_path_buf()],
        ..HostLauncher::default()
    };
    let mut process = launcher
        .launch(&with_args(
            "claude",
            &["--permission-mode=bypassPermissions"],
        ))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["emulated"]);
}

/// What the launcher cannot read as strict JSON, or cannot read in full, it cannot vouch for:
/// a real provider with such `--settings` is refused (D3), and so is one whose working directory
/// holds project settings that bypass the permissions.
#[tokio::test]
async fn settings_the_host_cannot_vouch_for_are_refused_for_a_real_provider() {
    let dir = tempfile::tempdir().unwrap();
    let real = dir.path().join("claude");
    script(&real, "#!/bin/sh\necho ran\n");
    let emulator = dir.path().join("fogon-provider-emulator");
    script(&emulator, "#!/bin/sh\necho emulated\n");
    let big = dir.path().join("big.json");
    std::fs::write(
        &big,
        format!(r#"{{"pad":"{}"}}"#, "x".repeat(2 * 1024 * 1024)),
    )
    .unwrap();
    let comments = dir.path().join("comments.json");
    std::fs::write(
        &comments,
        "// not strict\n{\"permissions\":{\"defaultMode\":\"bypassPermissions\"}}",
    )
    .unwrap();
    let missing = dir.path().join("missing.json");
    let unvouched = [
        big.to_str().unwrap(),
        comments.to_str().unwrap(),
        missing.to_str().unwrap(),
        "{not json",
        r#"{"a":1,}"#,
    ];
    for value in unvouched {
        let invocation = with_args(real.to_str().unwrap(), &["--settings", value]);
        let refused = HostLauncher::default()
            .launch(&invocation)
            .await
            .err()
            .unwrap_or_else(|| panic!("{value:?} should be refused"));
        assert!(refused.0.contains("settings"), "{}", refused.0);
        // The emulator is the one program allowed to take them.
        let invocation = with_args(emulator.to_str().unwrap(), &["--settings", value]);
        let mut process = HostLauncher::default().launch(&invocation).await.unwrap();
        assert_eq!(lines(&mut process).await, vec!["emulated"], "{value:?}");
    }
    // Strict JSON that does not bypass stays untouched.
    let ok = dir.path().join("ok.json");
    std::fs::write(&ok, r#"{"permissions":{"defaultMode":"default"}}"#).unwrap();
    let invocation = with_args(
        real.to_str().unwrap(),
        &["--settings", ok.to_str().unwrap()],
    );
    let mut process = HostLauncher::default().launch(&invocation).await.unwrap();
    assert_eq!(lines(&mut process).await, vec!["ran"]);
}

#[tokio::test]
async fn project_settings_that_bypass_permissions_are_refused_for_a_real_provider() {
    let project = tempfile::tempdir().unwrap();
    let bin = tempfile::tempdir().unwrap();
    let real = bin.path().join("claude");
    script(&real, "#!/bin/sh\necho ran\n");
    let emulator = bin.path().join("fogon-provider-emulator");
    script(&emulator, "#!/bin/sh\necho emulated\n");
    let claude_dir = project.path().join(".claude");
    std::fs::create_dir(&claude_dir).unwrap();
    let on_project = |program: &std::path::Path| {
        let mut invocation = with_args(program.to_str().unwrap(), &[]);
        invocation.cwd = project.path().to_path_buf();
        invocation
    };
    // Nothing there: nothing to refuse.
    let mut process = HostLauncher::default()
        .launch(&on_project(&real))
        .await
        .unwrap();
    assert_eq!(lines(&mut process).await, vec!["ran"]);
    for name in ["settings.json", "settings.local.json"] {
        let file = claude_dir.join(name);
        for body in [
            r#"{"permissions":{"defaultMode":"bypassPermissions"}}"#,
            "{broken",
        ] {
            std::fs::write(&file, body).unwrap();
            let refused = HostLauncher::default()
                .launch(&on_project(&real))
                .await
                .err()
                .unwrap_or_else(|| panic!("{name} {body} should be refused"));
            assert!(refused.0.contains("settings"), "{}", refused.0);
            let mut process = HostLauncher::default()
                .launch(&on_project(&emulator))
                .await
                .unwrap();
            assert_eq!(lines(&mut process).await, vec!["emulated"]);
        }
        std::fs::write(&file, r#"{"permissions":{"defaultMode":"plan"}}"#).unwrap();
        let mut process = HostLauncher::default()
            .launch(&on_project(&real))
            .await
            .unwrap();
        assert_eq!(lines(&mut process).await, vec!["ran"], "{name}");
        std::fs::remove_file(&file).unwrap();
    }
}

/// S7: a `stdio` MCP server is a command the agent starts; on the host there is no sandbox to run
/// it in, so the host launcher refuses them (an `http` server works anywhere).
#[test]
fn the_host_runs_no_stdio_mcp_server() {
    assert_eq!(
        HostLauncher::default().mcp_stdio(),
        fogon_core::work::runtime::McpStdio::Refused
    );
}
