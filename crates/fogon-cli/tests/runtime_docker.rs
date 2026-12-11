//! `fogon runtime serve --launcher docker`: a run goes to `docker run` with the image of
//! `--image` and the hardening flags, and its output is read like any agent's. A fake `docker`
//! stands in for the daemon (the real one is the launcher's own `docker_real` test).

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)] // test code may panic

mod support;

use std::os::unix::fs::PermissionsExt;
use std::process::Stdio;
use std::time::{Duration, Instant};

use fogon_core::work::application::PostMessage;
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Origin, Project, RunStatus, TicketKey};
use fogon_orchestrator_client::UserClient;
use support::{Machine, Server, text};

const STREAM: &str = r#"{"type":"system","subtype":"init","session_id":"docker-1"}
{"type":"assistant","message":{"id":"m1","role":"assistant","content":[{"type":"text","text":"hi"}],"usage":{"input_tokens":1,"output_tokens":2}},"parent_tool_use_id":null}
{"type":"result","subtype":"success","is_error":false,"result":"hi","session_id":"docker-1","usage":{"input_tokens":1,"output_tokens":2}}
"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_runtime_with_the_docker_launcher_runs_the_agent_in_a_hardened_container() {
    let server_machine = Machine::new();
    let runtime_machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&server_machine, dir.path(), &[]);
    let user = UserClient::new(&server.url, &server.admin).unwrap();
    user.apply_project(&Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    ))
    .await
    .unwrap();

    // A `docker` that logs its arguments and answers `run` with the agent's stream.
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let log = dir.path().join("docker.log");
    let fake = bin.join("docker");
    std::fs::write(
        &fake,
        format!(
            "#!/bin/sh\necho \"$@\" >> {log}\n[ \"$1\" = run ] && cat <<'EOS'\n{STREAM}EOS\nexit 0\n",
            log = log.display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();

    let made = server_machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "registration",
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    let registered = runtime_machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            &server.url,
            "--name",
            "box",
            "--launcher",
            "docker",
            "--token-stdin",
        ],
        &text(&made.stdout),
    );
    assert_eq!(
        registered.status.code(),
        Some(0),
        "{}",
        text(&registered.stderr)
    );

    let path = format!(
        "{}:{}",
        bin.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut runtime = runtime_machine
        .command()
        .env("PATH", path)
        .args([
            "runtime",
            "serve",
            "--image",
            "fogon-agent:fake",
            "--gateway-bind",
            "127.0.0.1",
            "--root",
        ])
        .arg(dir.path().join("work"))
        .args(["--docker-memory", "1g", "--docker-pids", "99"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("the runtime starts");

    user.post_message(&PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "say hi".to_owned(),
        submission_id: None,
        origin: Origin::Api,
    })
    .await
    .unwrap();
    let key: TicketKey = "FOGO-1".parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let runs = user.runs(&key).await.unwrap_or_default();
        if runs
            .first()
            .is_some_and(|run| run.status == RunStatus::Succeeded)
        {
            assert_eq!(runs[0].runtime.as_deref(), Some("box"));
            break;
        }
        assert!(
            Instant::now() < deadline,
            "the run never succeeded: {runs:?}"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let _ = runtime.kill();
    let _ = runtime.wait();

    let calls = std::fs::read_to_string(&log).unwrap();
    let run = calls
        .lines()
        .find(|l| l.starts_with("run "))
        .expect("docker run was called");
    // On Linux the name maps to the address the gateway listens on (`--gateway-bind`); elsewhere
    // Docker's `host-gateway` reaches the forwarded loopback.
    let add_host = if cfg!(target_os = "linux") {
        "--add-host host.docker.internal:127.0.0.1"
    } else {
        "--add-host host.docker.internal:host-gateway"
    };
    for expected in [
        add_host,
        "--cap-drop ALL",
        "--security-opt no-new-privileges",
        "--read-only",
        "--memory 1g",
        "--pids-limit 99",
        // The run files (guard policy, tool configuration) are written inside the container
        // first, then claude runs under the guard.
        "fogon-agent:fake sh -c",
        "exec \"$@\" fogon-run claude",
        "--permission-mode bypassPermissions",
        "--settings",
        // The login volume is the project's own; the container carries its runtime's label.
        "src=fogon-agent-login-fogon,dst=/home/agent/.claude",
        "--label dev.fogon.runtime=box",
    ] {
        assert!(run.contains(expected), "{expected:?} missing from: {run}");
    }
    // At start the runtime removed what an earlier crash left of its own, and only its own.
    assert!(
        calls.lines().any(
            |l| l == "ps -aq --filter label=dev.fogon.run --filter label=dev.fogon.runtime=box"
        ),
        "{calls}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_docker_user_or_login_volume_that_splits_an_option_list_is_refused_at_start() {
    let server_machine = Machine::new();
    let runtime_machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&server_machine, dir.path(), &[]);
    let made = server_machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "registration",
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    let registered = runtime_machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            &server.url,
            "--name",
            "box",
            "--launcher",
            "docker",
            "--token-stdin",
        ],
        &text(&made.stdout),
    );
    assert_eq!(
        registered.status.code(),
        Some(0),
        "{}",
        text(&registered.stderr)
    );
    for flags in [
        ["--docker-user", "root"],
        ["--docker-user", "1000,uid=0"],
        ["--docker-login-volume", "vol,dst=/etc"],
    ] {
        let out = runtime_machine
            .command()
            .args(["runtime", "serve", "--gateway-bind", "127.0.0.1", "--root"])
            .arg(dir.path().join("work"))
            .args(flags)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "{flags:?}: {}",
            text(&out.stderr)
        );
        assert!(
            text(&out.stderr).contains(flags[1]),
            "{}",
            text(&out.stderr)
        );
    }
}
