//! `fogond` in local mode with the production wiring (R6 exit criterion): a chat message becomes a
//! ticket with a key, the daemon's own runtime runs the agent (the provider emulator, through the
//! host launcher the factory names) and the result shows in the chat and on the board.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

mod common;

use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use common::Home;
use serde_json::{Value, json};

const WITHIN: Duration = Duration::from_secs(30);
const SCRIPT_VAR: &str = "FOGON_PROVIDER_EMULATOR_SCRIPT";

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

fn line(value: &Value) -> String {
    format!("{value}\n")
}

/// What the agent prints: a session, one answer, the result.
fn stream(answer: &str) -> String {
    [
        line(&json!({"type":"system","subtype":"init","session_id":"emu-1"})),
        line(
            &json!({"type":"assistant","message":{"id":"m1","role":"assistant",
            "content":[{"type":"text","text":answer}],
            "usage":{"input_tokens":10,"output_tokens":4}},"parent_tool_use_id":null}),
        ),
        line(
            &json!({"type":"result","subtype":"success","is_error":false,"result":answer,
            "session_id":"emu-1","usage":{"input_tokens":30,"output_tokens":17}}),
        ),
    ]
    .concat()
}

fn git(args: &[&str], dir: &std::path::Path) {
    let status = Command::new("git")
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn until(what: &str, mut ready: impl FnMut() -> Option<Value>) -> Value {
    let deadline = Instant::now() + WITHIN;
    loop {
        if let Some(found) = ready() {
            return found;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn a_chat_message_becomes_a_ticket_the_local_runtime_runs_it_and_the_result_shows() {
    let mut home = Home::new();
    home.hosts_runtime = true;
    let root = home.dir.path().canonicalize().unwrap();
    // The project's repository is a local bare one the machine's git config maps the URL to.
    let bare = root.join("demo.git");
    std::fs::create_dir(&bare).unwrap();
    git(&["init", "--quiet", "--bare"], &bare);
    std::fs::write(
        root.join(".gitconfig"),
        format!(
            "[url \"file://{}\"]\n\tinsteadOf = https://github.com/example/demo\n",
            bare.display()
        ),
    )
    .unwrap();
    let bin = root.join("bin");
    std::fs::create_dir(&bin).unwrap();
    std::os::unix::fs::symlink(emulator(), bin.join("claude")).unwrap();
    let script = root.join("script.json");
    let answer = "The landing page is ready.";
    std::fs::write(
        &script,
        json!({"version":1,"rules":[
            {"args_contain":["-p"],"stdout":stream(answer),"exit":0}
        ]})
        .to_string(),
    )
    .unwrap();
    let claude = bin.join("claude");
    let daemon = home.start_with_env(
        &[
            "--claude",
            claude.to_str().unwrap(),
            "--pass-env",
            SCRIPT_VAR,
        ],
        &[(SCRIPT_VAR, script.to_str().unwrap())],
    );

    // The factory's project is on the local orchestrator with a key prefix.
    let chat = until("the project on the orchestrator", || {
        let reply = daemon.post("/v1/chat/demo/chats", &json!({}), &[]);
        (reply.status == 200 || reply.status == 201).then(|| reply.json())
    });
    let id = chat["id"].as_str().unwrap().to_owned();
    assert_eq!(id, "DEMO-1");

    let sent = daemon.post(
        &format!("/v1/chat/demo/chats/{id}/messages"),
        &json!({"text": "please add a landing page\nwith a waitlist form"}),
        &[("Idempotency-Key", "one")],
    );
    assert_eq!(sent.status, 201, "{}", sent.body);

    // The agent's answer comes back in the thread.
    let thread = until("the agent's answer", || {
        let thread = daemon
            .get(&format!("/v1/chat/demo/chats/{id}/messages"), &[])
            .json();
        thread.to_string().contains(answer).then_some(thread)
    });
    let texts: Vec<&str> = thread["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["author"] != "fogond")
        .map(|m| m["text"].as_str().unwrap())
        .collect();
    assert_eq!(
        texts,
        ["please add a landing page\nwith a waitlist form", answer]
    );

    // The board holds the ticket, in review, and the activity holds its run.
    let board = until("the ticket in review", || {
        let board = daemon.get("/v1/service?project=demo", &[]).json();
        let text = board.to_string();
        (text.contains("DEMO-1") && text.contains("ready_for_human")).then_some(board)
    });
    assert!(board["pass"].to_string().contains("DEMO-1"), "{board}");
    let activity = daemon.get("/v1/activity", &[]).json();
    assert!(
        activity["runs"].to_string().contains("DEMO-1"),
        "{activity}"
    );
}
