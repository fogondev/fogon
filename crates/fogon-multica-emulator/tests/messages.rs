//! `listTaskMessages` (multica.yaml 1.7.0, FOGO-92) over real HTTP: the seeded messages of a run
//! after `since`, sorted, with Multica's answers for a bad `since` and an unknown run.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};
use support::{Answer, TOKEN, WORKSPACE, exchange, request, seed_path};

/// The running run of FOGO-2.
const RUN: &str = "00000000-0000-4000-8000-000000000114";
/// A run with no seeded messages.
const QUIET_RUN: &str = "00000000-0000-4000-8000-000000000115";

fn seeded(messages: &Value) -> Emulator {
    let text = std::fs::read_to_string(seed_path()).expect("the example seed");
    let mut seed: Value = serde_json::from_str(&text).expect("JSON");
    seed["task_messages"] = messages.clone();
    Emulator::start(Seed::from_json(&seed.to_string()).expect("a valid seed")).expect("it starts")
}

fn messages() -> Value {
    // Out of order on purpose; `content` and `output` are fixture text a client must not read.
    json!({RUN: [
        {"seq": 3, "type": "tool_use", "tool": "Edit", "input": {"file_path": "a.rs"}, "call_id": "c3"},
        {"seq": 1, "type": "text", "content": "hello"},
        {"seq": 2, "type": "tool_result", "tool": "Read", "output": "long output"},
    ]})
}

fn read(emulator: &Emulator, run: &str, query: &str) -> Answer {
    let auth = format!("Authorization: Bearer {TOKEN}");
    let workspace = format!("X-Workspace-Slug: {WORKSPACE}");
    let path = format!("/api/tasks/{run}/messages{query}");
    exchange(
        emulator.local_addr(),
        &request("GET", &path, &[&auth, &workspace], ""),
    )
    .expect("an answer")
}

fn seqs(answer: &Answer) -> Vec<u64> {
    answer
        .body
        .as_array()
        .expect("a bare array")
        .iter()
        .map(|m| m["seq"].as_u64().unwrap())
        .collect()
}

#[test]
fn messages_come_sorted_after_since_and_whole_without_it() {
    let emulator = seeded(&messages());
    assert_eq!(seqs(&read(&emulator, RUN, "")), [1, 2, 3]);
    assert_eq!(seqs(&read(&emulator, RUN, "?since=0")), [1, 2, 3]);
    assert_eq!(seqs(&read(&emulator, RUN, "?since=1")), [2, 3]);
    assert_eq!(seqs(&read(&emulator, RUN, "?since=3")), Vec::<u64>::new());
    let all = read(&emulator, RUN, "?since=0");
    assert_eq!(all.body[2]["call_id"], "c3");
    assert_eq!(all.body[1]["output"], "long output");
}

#[test]
fn a_run_without_messages_has_none_and_an_unknown_run_is_404() {
    let emulator = seeded(&messages());
    assert_eq!(read(&emulator, QUIET_RUN, "?since=0").body, json!([]));
    let unknown = read(
        &emulator,
        "00000000-0000-4000-8000-0000000009ff",
        "?since=0",
    );
    assert_eq!(unknown.status, 404);
    assert_eq!(unknown.body, json!({"error": "task not found"}));
}

#[test]
fn a_since_that_is_not_a_non_negative_integer_is_400() {
    let emulator = seeded(&messages());
    for query in [
        "?since=x",
        "?since=-1",
        "?since=",
        "?since=1.5",
        "?limit=5",
        "?since=1&x=2",
    ] {
        let answer = read(&emulator, RUN, query);
        assert_eq!(answer.status, 400, "{query}");
        assert_eq!(answer.body, json!({"error": "invalid since parameter"}));
    }
}

#[test]
fn a_seed_with_bad_messages_is_refused_naming_the_path() {
    let text = std::fs::read_to_string(seed_path()).expect("the example seed");
    let seed = |messages: Value| {
        let mut seed: Value = serde_json::from_str(&text).expect("JSON");
        seed["task_messages"] = messages;
        Seed::from_json(&seed.to_string())
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let stranger = "00000000-0000-4000-8000-0000000009ff";
    let cases = [
        (json!({stranger: []}), "not a seeded run"),
        (
            json!({RUN: [{"seq": 1, "type": "text"}, {"seq": 1, "type": "text"}]}),
            "duplicate seq",
        ),
        (
            json!({RUN: [{"seq": -1, "type": "text"}]}),
            "must be a non-negative integer",
        ),
        (json!({RUN: [{"seq": 1}]}), "must be a non-empty string"),
        (json!({RUN: "x"}), "not an array"),
        (json!([]), "not an object"),
    ];
    for (messages, why) in cases {
        let error = seed(messages).expect_err("refused");
        assert!(error.contains(why), "{error}");
    }
    assert!(seed(messages()).is_ok());
}

#[test]
fn the_state_dump_keeps_the_messages() {
    let emulator = seeded(&messages());
    assert_eq!(emulator.state()["task_messages"][RUN][0]["seq"], 3);
}
