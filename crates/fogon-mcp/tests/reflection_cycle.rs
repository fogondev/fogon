//! D71 end to end: the real `fogon-mcp` hooks and server against the Multica emulator. A turn on
//! an open issue registers one reflection wakeup; moving the issue to `ready_for_human` wakes the agent; the
//! woken run registers nothing more, is kept going until it reflects, then may end.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use brasa_core::application::ports::{EventQuery, MemoryStore as _};
use brasa_core::domain::{EventKind, SpaceId};
use brasa_sqlite::SqliteStore;
use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};

/// The project the CISO's sessions belong to: the space its memory lives in.
const PROJECT: &str = "fogon";
const TOKEN: &str = "mul_placeholder_token";
const WS_ID: &str = "00000000-0000-4000-8000-000000000001";
const CISO: &str = "00000000-0000-4000-8000-00000000000e";
/// FOGO-2, `in_dev`; the CISO's run on it is running.
const ISSUE: &str = "00000000-0000-4000-8000-000000000102";
const RUN: &str = "00000000-0000-4000-8000-000000000114";

fn emulator() -> Emulator {
    let seed = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../fogon-multica-emulator/examples/handmade-brigade.json");
    let emulator = Emulator::start(Seed::from_file(&seed).unwrap()).unwrap();
    // A person opened the issue, as `GET /api/issues/{id}` reports it.
    emulator.with_state(|state| {
        let issue = &mut state["issues"][1];
        issue["creator_type"] = json!("member");
        issue["creator_id"] = json!("00000000-0000-4000-8000-0000000000aa");
    });
    emulator
}

/// `fogon-mcp <command>` as the CISO's run `run` sees it, over the emulator.
fn fogon_mcp(command: &str, url: &str, run: &str, db: &Path) -> Command {
    let mut process = Command::new(env!("CARGO_BIN_EXE_fogon-mcp"));
    process
        .args([
            command,
            "--project",
            PROJECT,
            "--role",
            "ciso",
            "--agent",
            "ciso",
        ])
        .arg("--db")
        .arg(db)
        .env_remove("MULTICA_TASK_ENV_FILE")
        .env("MULTICA_SERVER_URL", url)
        .env("MULTICA_TOKEN", TOKEN)
        .env("MULTICA_WORKSPACE_ID", WS_ID)
        .env("MULTICA_TASK_ID", run)
        .env("MULTICA_AGENT_ID", CISO)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process
}

fn hook(command: &str, url: &str, run: &str, db: &Path, event: &Value) -> Output {
    let mut child = fogon_mcp(command, url, run, db).spawn().unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(event.to_string().as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{command}");
    out
}

fn turn(url: &str, run: &str, db: &Path) -> String {
    let event = json!({"hook_event_name": "UserPromptSubmit", "prompt": "go"});
    String::from_utf8(hook("pack", url, run, db, &event).stdout).unwrap()
}

fn stop(url: &str, run: &str, db: &Path, active: bool) -> String {
    let event = json!({"hook_event_name": "Stop", "stop_hook_active": active});
    String::from_utf8(hook("reflected", url, run, db, &event).stdout).unwrap()
}

/// Calls `reflect` once through the memory server, as the woken role does.
fn reflect(url: &str, run: &str, db: &Path) -> Value {
    let mut child = fogon_mcp("serve", url, run, db).spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut send = |message: Value| writeln!(stdin, "{message}").unwrap();
    send(
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "test", "version": "0"}}}),
    );
    send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
    send(
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {
        "name": "reflect", "arguments": {"task": "FOGO-2", "lessons": []}}}),
    );
    let reply = loop {
        let mut line = String::new();
        assert!(stdout.read_line(&mut line).unwrap() > 0, "server closed");
        let message: Value = serde_json::from_str(&line).unwrap();
        if message["id"] == 2 {
            break message;
        }
    };
    let _ = child.kill();
    let _ = child.wait();
    reply["result"].clone()
}

fn wakeups(emulator: &Emulator) -> Vec<Value> {
    emulator.state()["wakeups"][ISSUE]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn set_status(emulator: &Emulator, status: &str) -> Vec<Value> {
    let before = emulator.state()["task_runs"][ISSUE]
        .as_array()
        .map_or(0, Vec::len);
    // The emulator's own endpoint, as the workflow or a person moves the issue.
    let addr = emulator.local_addr();
    let body = json!({"status": status}).to_string();
    let mut stream = std::net::TcpStream::connect(addr).unwrap();
    write!(
        stream,
        "POST /_emulator/issues/{ISSUE}/status HTTP/1.1\r\nHost: e\r\nAuthorization: Bearer \
         {TOKEN}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    let mut answer = String::new();
    std::io::Read::read_to_string(&mut stream, &mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let runs = emulator.state()["task_runs"][ISSUE]
        .as_array()
        .cloned()
        .unwrap();
    runs.into_iter().skip(before).collect()
}

/// How many `Closed` events the database holds in `space`.
fn closes_in(db: &Path, space: &str) -> usize {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        let store = SqliteStore::open_read_only(db).await.unwrap();
        let events = store
            .events(&EventQuery {
                space: SpaceId::new(space).unwrap(),
                entry: None,
                task: None,
                kinds: vec![EventKind::Closed],
                limit: 1_000,
            })
            .await
            .unwrap();
        store.close().await;
        events.len()
    })
}

fn db() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("memory.db");
    (dir, db)
}

#[test]
fn a_finished_issue_wakes_its_agent_once_and_the_run_ends_only_after_reflecting() {
    let emulator = emulator();
    let url = emulator.url().to_owned();
    let (_dir, db) = db();

    // Turns on the open issue: the pack, and one wakeup however many turns there are.
    assert!(turn(&url, RUN, &db).contains("# Context pack"));
    turn(&url, RUN, &db);
    let registered = wakeups(&emulator);
    assert_eq!(registered.len(), 1);
    assert_eq!(registered[0]["agent_id"], CISO);
    assert_eq!(
        registered[0]["condition"],
        json!({"type": "issue_field", "field": "status", "value": "ready_for_human"})
    );
    // Not done yet: nothing is owed, the turn ends.
    assert_eq!(stop(&url, RUN, &db, false), "");

    // The issue is ready for the human: the CISO, and only the CISO, is woken once.
    let fired = set_status(&emulator, "ready_for_human");
    assert_eq!(fired.len(), 1);
    assert_eq!(fired[0]["agent_id"], CISO);
    let woken = fired[0]["id"].as_str().unwrap().to_owned();
    let instruction = fired[0]["instruction"].as_str().unwrap();
    assert!(instruction.contains("`reflect`") && instruction.contains("FOGO-2"));

    // The woken run registers no new wakeup (it would fire again at once).
    turn(&url, &woken, &db);
    assert_eq!(wakeups(&emulator).len(), 1);
    assert_eq!(
        emulator.state()["task_runs"][ISSUE]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    // It cannot end before reflecting, except when a stop hook already kept it going.
    let held: Value = serde_json::from_str(&stop(&url, &woken, &db, false)).unwrap();
    assert_eq!(held["decision"], "block");
    assert!(held["reason"].as_str().unwrap().contains("FOGO-2"));
    assert_eq!(stop(&url, &woken, &db, true), "");

    // It reflects (no lessons: nothing verified taught anything), and may end.
    let result = reflect(&url, &woken, &db);
    assert_ne!(result["isError"], true, "{result}");
    assert_eq!(stop(&url, &woken, &db, false), "");
    // S2: the close landed in the project's space, and nowhere else.
    assert_eq!(closes_in(&db, PROJECT), 1);
    assert_eq!(closes_in(&db, "default"), 0);
    assert_eq!(closes_in(&db, "ciso"), 0);

    // The human closes the issue: nothing more fires, nothing is left waiting.
    assert_eq!(set_status(&emulator, "done").len(), 0);
    assert!(wakeups(&emulator).iter().all(|w| w["enabled"] == false));

    // Every request was one the contract has.
    assert_eq!(emulator.log()["unexpected"], json!([]));
}
