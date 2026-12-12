//! The R3 exit criterion: the orchestrator and a runtime as two real processes that only meet over
//! HTTP. `fogon orchestrator serve` listens on an ephemeral loopback port; `fogon runtime serve`
//! (host launcher, `fogon-provider-emulator` as the agent) registers with a one-time token, claims
//! runs and runs them. The control plane's clock runs 30 times faster (a test hook that exists
//! only in debug builds with `test-credential-store`), so a 60 s lease lapses in 2 s.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::print_stderr,
    clippy::too_many_lines
)] // test code may panic

mod support;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use fogon_core::work::application::PostMessage;
use fogon_core::work::domain::{
    AgentProfile, EventKind, KeyPrefix, Origin, Project, Run, RunStatus, TicketKey, TicketStatus,
};
use fogon_orchestrator_client::UserClient;
use serde_json::{Value, json};
use support::{Machine, Server, signal, text};

const SCALE: &str = "30";

// ---- the agent's stream, as the emulator prints it

fn line(value: &Value) -> String {
    format!("{value}\n")
}

fn init(session: &str) -> String {
    line(&json!({"type":"system","subtype":"init","session_id":session}))
}

fn said(id: &str, words: &str, output: u64) -> String {
    line(
        &json!({"type":"assistant","message":{"id":id,"role":"assistant",
        "content":[{"type":"text","text":words}],
        "usage":{"input_tokens":10,"output_tokens":output}},"parent_tool_use_id":null}),
    )
}

fn tool_use(id: &str, call: &str, command: &str) -> String {
    line(
        &json!({"type":"assistant","message":{"id":id,"role":"assistant",
        "content":[{"type":"tool_use","id":call,"name":"Bash","input":{"command":command}}],
        "usage":{"input_tokens":10,"output_tokens":3}},"parent_tool_use_id":null}),
    )
}

fn tool_result(call: &str, content: &str) -> String {
    line(&json!({"type":"user","message":{"role":"user",
        "content":[{"type":"tool_result","tool_use_id":call,"content":content}]},
        "parent_tool_use_id":null}))
}

fn done(session: &str, result: &str) -> String {
    line(
        &json!({"type":"result","subtype":"success","is_error":false,"result":result,
        "session_id":session,"usage":{"input_tokens":30,"output_tokens":17}}),
    )
}

// ---- the scene

fn emulator() -> PathBuf {
    let find = || {
        let exe = std::env::current_exe().expect("test executable");
        exe.ancestors()
            .map(|dir| dir.join("fogon-provider-emulator"))
            .find(|bin| bin.is_file())
    };
    find().unwrap_or_else(|| {
        let built = Command::new("cargo")
            .args(["build", "-p", "fogon-provider-emulator"])
            .status()
            .expect("cargo");
        assert!(built.success());
        find().expect("the emulator is built")
    })
}

/// The agent's script: FOGO-2 and FOGO-3 hang (to be cancelled, to be orphaned), everything else
/// answers, and a resumed session answers differently.
fn script(log: &Path) -> Value {
    let first = [
        init("emu-session-1"),
        said("msg_1", "looking", 5),
        tool_use("msg_2", "toolu_1", "git status --short"),
        tool_result("toolu_1", "M src/lib.rs"),
        said("msg_3", "first answer", 9),
        done("emu-session-1", "first answer"),
    ]
    .concat();
    let second = [
        init("emu-session-1"),
        said("msg_4", "second answer", 6),
        done("emu-session-1", "second answer"),
    ]
    .concat();
    let hang = |ticket: &str| {
        json!({"args_contain":["-p"],"env":{"FOGON_TICKET":{"equals":ticket}},
            "sleep_ms":20_000,"stdout":init("hung"),"exit":0})
    };
    json!({"version":1,"log":log,"rules":[
        hang("FOGO-2"),
        hang("FOGO-3"),
        {"args_contain":["--resume","emu-session-1"],"stdout":second,"exit":0},
        {"args_contain":["-p"],"stdout":first,"exit":0},
    ]})
}

async fn eventually<F, Fut>(what: &str, mut check: F)
where
    F: FnMut() -> Fut,
    Fut: Future<Output = bool>,
{
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        if check().await {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting for {what}");
}

async fn runs(user: &UserClient, key: &str) -> Vec<Run> {
    user.runs(&key.parse::<TicketKey>().unwrap()).await.unwrap()
}

async fn wait_run(user: &UserClient, key: &str, index: usize, status: RunStatus) -> Run {
    let what = format!("run {index} of {key} to be {status:?}");
    eventually(&what, || async {
        runs(user, key)
            .await
            .get(index)
            .is_some_and(|run| run.status == status)
    })
    .await;
    runs(user, key).await.remove(index)
}

async fn post(user: &UserClient, words: &str, ticket: Option<&str>) {
    user.post_message(&PostMessage {
        project: "fogon".to_owned(),
        ticket: ticket.map(|key| key.parse::<TicketKey>().unwrap()),
        text: words.to_owned(),
        submission_id: None,
        origin: Origin::Api,
    })
    .await
    .unwrap();
}

/// The TCP ports a process listens on, by `lsof`; `None` when `lsof` is not installed.
fn listening(pid: u32) -> Option<String> {
    let out = Command::new("lsof")
        .args([
            "-a",
            "-p",
            &pid.to_string(),
            "-iTCP",
            "-sTCP:LISTEN",
            "-n",
            "-P",
        ])
        .output()
        .ok()?;
    Some(text(&out.stdout))
}

fn spawn_runtime(machine: &Machine, root: &Path, script: &Path) -> Child {
    let logs = std::fs::File::create(root.join("runtime.log")).unwrap();
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::os::unix::fs::symlink(emulator(), bin.join("claude")).unwrap();
    machine
        .command()
        .args(["runtime", "serve", "--claude-program"])
        .arg(bin.join("claude"))
        .arg("--root")
        .arg(root.join("work"))
        .args(["--pass-env", "FOGON_PROVIDER_EMULATOR_SCRIPT"])
        .env("FOGON_PROVIDER_EMULATOR_SCRIPT", script)
        .env("FOGON_TEST_TIME_SCALE", SCALE)
        .stdout(Stdio::null())
        .stderr(logs)
        .spawn()
        .expect("the runtime starts")
}

#[tokio::test(flavor = "multi_thread")]
async fn a_runtime_in_another_process_claims_runs_streams_events_resumes_cancels_and_is_lost_with_its_lease()
 {
    let started = Instant::now();
    let orchestrator_machine = Machine::new();
    let runtime_machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(
        &orchestrator_machine,
        dir.path(),
        &[("FOGON_TEST_TIME_SCALE", SCALE)],
    );
    let user = UserClient::new(&server.url, &server.admin).unwrap();
    user.apply_project(&Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    ))
    .await
    .unwrap();

    // The runtime machine registers with a one-time token and keeps its own token in its keychain.
    let made = orchestrator_machine.run(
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
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let registered = runtime_machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            &server.url,
            "--name",
            "remote-mac",
            "--launcher",
            "host",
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

    let log = dir.path().join("emulator.log");
    let script_path = dir.path().join("script.json");
    std::fs::write(&script_path, script(&log).to_string()).unwrap();
    let mut runtime = spawn_runtime(&runtime_machine, dir.path(), &script_path);
    let runtime_pid = runtime.id();

    // 1. A message becomes a ticket; the remote runtime claims the run and the ticket gets to review.
    post(&user, "Fix the login\nit fails on Safari", None).await;
    let first = wait_run(&user, "FOGO-1", 0, RunStatus::Succeeded).await;
    assert_eq!(
        first.runtime.as_deref(),
        Some("remote-mac"),
        "claimed by the remote runtime"
    );
    let key: TicketKey = "FOGO-1".parse().unwrap();
    assert_eq!(
        user.ticket(&key).await.unwrap().status,
        TicketStatus::InReview
    );

    // 2. Its events arrived in order, with nothing missing.
    let events = user.run_events(&first.id, 0, 1000).await.unwrap();
    let seqs: Vec<u64> = events.iter().map(|event| event.seq).collect();
    assert_eq!(
        seqs,
        (1..=events.len() as u64).collect::<Vec<_>>(),
        "no gap, in order"
    );
    let kinds: Vec<EventKind> = events
        .iter()
        .map(|event| event.kind)
        .filter(|kind| *kind != EventKind::Usage)
        .collect();
    assert_eq!(
        kinds,
        [
            EventKind::Session,
            EventKind::Text,
            EventKind::ToolUse,
            EventKind::ToolResult,
            EventKind::Text
        ]
    );

    // 3. A second message resumes the session.
    post(&user, "Also check Firefox", Some("FOGO-1")).await;
    let second = wait_run(&user, "FOGO-1", 1, RunStatus::Succeeded).await;
    assert_eq!(second.session_out.as_deref(), Some("emu-session-1"));
    let calls = std::fs::read_to_string(&log).unwrap();
    let resumed: Vec<bool> = calls
        .lines()
        .map(|call| call.contains("--resume"))
        .collect();
    assert_eq!(
        resumed,
        [false, true],
        "the first turn is fresh and the second resumes: {calls}"
    );

    // 4. The runtime opens no public listening socket: its only one is the agent gateway (D132),
    // on the loopback; the orchestrator, by contrast, listens for the network.
    match (listening(runtime_pid), listening(server.pid())) {
        (Some(runtime_ports), Some(server_ports)) => {
            assert!(
                server_ports.contains("LISTEN"),
                "lsof must see the server's socket for this check to mean anything: {server_ports:?}"
            );
            assert!(
                runtime_ports
                    .lines()
                    .filter(|line| line.contains("LISTEN"))
                    .all(|line| line.contains("127.0.0.1:") || line.contains("[::1]:")),
                "the runtime listens beyond the loopback: {runtime_ports}"
            );
        }
        _ => eprintln!("skipping the listening-socket check: lsof is not installed"),
    }

    // 5. A cancel stops a run that is in the middle of its turn.
    post(&user, "Slow one", None).await;
    wait_run(&user, "FOGO-2", 0, RunStatus::Running).await;
    user.cancel_ticket(&"FOGO-2".parse().unwrap())
        .await
        .unwrap();
    wait_run(&user, "FOGO-2", 0, RunStatus::Cancelled).await;

    // 6. Killing the runtime process loses the run once its lease lapses.
    post(&user, "Another slow one", None).await;
    wait_run(&user, "FOGO-3", 0, RunStatus::Running).await;
    signal(runtime_pid, "KILL");
    let _ = runtime.wait();
    let lost = wait_run(&user, "FOGO-3", 0, RunStatus::Lost).await;
    assert_eq!(lost.runtime.as_deref(), Some("remote-mac"));

    eprintln!("cross-process scenario took {:?}", started.elapsed());
}
