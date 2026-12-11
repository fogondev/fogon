//! The writes of contract 1.5.0 (the CI gate's, D76) over real HTTP: comments, status and assignee,
//! metadata and children, with the strictness of the rest of the emulator.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_multica_emulator::Emulator;
use serde_json::{Value, json};
use support::{call, get, seed};

const ISSUE: &str = "00000000-0000-4000-8000-000000000102";
const GATE_AGENT: &str = "00000000-0000-4000-8000-00000000000e";
const ASSIGNEE: &str = "00000000-0000-4000-8000-00000000000a";
const UNKNOWN: &str = "00000000-0000-4000-8000-0000000000ff";

fn start() -> (Emulator, std::net::SocketAddr) {
    let emulator = Emulator::start(seed()).expect("the emulator starts");
    let addr = emulator.local_addr();
    (emulator, addr)
}

#[test]
fn a_comment_is_posted_by_the_agent_of_the_issues_latest_run_and_read_back_in_order() {
    let (emulator, addr) = start();
    let path = format!("/api/issues/{ISSUE}/comments");
    let first = call(addr, "POST", &path, &json!({"content": "one"}).to_string());
    assert_eq!(first.status, 201);
    assert_eq!(first.body["author_type"], "agent");
    assert_eq!(first.body["author_id"], GATE_AGENT);
    call(addr, "POST", &path, &json!({"content": "two"}).to_string());
    let listed = get(addr, &format!("{path}?fold=false")).body;
    let times: Vec<&str> = listed
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["created_at"].as_str().unwrap())
        .collect();
    assert!(times[0] < times[1], "{times:?}");
    assert_eq!(listed[1]["content"], "two");
    assert_eq!(emulator.log()["unexpected"].as_array().unwrap().len(), 0);
}

#[test]
fn a_reply_keeps_its_parent_and_a_parent_of_nowhere_is_refused() {
    let (emulator, addr) = start();
    let path = format!("/api/issues/{ISSUE}/comments");
    let top = call(addr, "POST", &path, &json!({"content": "note"}).to_string());
    assert_eq!(top.body["parent_id"], Value::Null);
    let parent = top.body["id"].as_str().unwrap().to_owned();
    let reply = call(
        addr,
        "POST",
        &path,
        &json!({"content": "answer", "parent_id": parent}).to_string(),
    );
    assert_eq!(
        (reply.status, reply.body["parent_id"].as_str()),
        (201, Some(parent.as_str()))
    );
    let listed = get(addr, &format!("{path}?fold=false")).body;
    assert_eq!(listed[1]["parent_id"], parent);
    let lost = call(
        addr,
        "POST",
        &path,
        &json!({"content": "answer", "parent_id": UNKNOWN}).to_string(),
    );
    assert_eq!(lost.status, 422);
    assert_eq!(emulator.log()["unexpected"].as_array().unwrap().len(), 0);
}

#[test]
fn the_status_and_the_assignee_change_and_bad_bodies_are_refused() {
    let (emulator, addr) = start();
    let path = format!("/api/issues/{ISSUE}");
    let moved = call(
        addr,
        "PUT",
        &path,
        &json!({"status": "integration"}).to_string(),
    );
    assert_eq!(
        (moved.status, moved.body["status"].as_str()),
        (200, Some("integration"))
    );
    let assigned = call(
        addr,
        "PUT",
        &path,
        &json!({"assignee_type": "agent", "assignee_id": ASSIGNEE}).to_string(),
    );
    assert_eq!(assigned.body["assignee_id"], ASSIGNEE);
    assert_eq!(
        call(
            addr,
            "PUT",
            &path,
            &json!({"status": "nowhere"}).to_string()
        )
        .status,
        422
    );
    let unknown_agent = json!({"assignee_type": "agent", "assignee_id": UNKNOWN});
    assert_eq!(
        call(addr, "PUT", &path, &unknown_agent.to_string()).status,
        422
    );
    for bad in [
        json!({}),
        json!({"status": "done", "assignee_id": ASSIGNEE}),
        json!({"assignee_id": ASSIGNEE}),
        json!({"title": "x"}),
    ] {
        assert_eq!(
            call(addr, "PUT", &path, &bad.to_string()).status,
            400,
            "{bad}"
        );
    }
    let missing = format!("/api/issues/{UNKNOWN}");
    assert_eq!(
        call(
            addr,
            "PUT",
            &missing,
            &json!({"status": "done"}).to_string()
        )
        .status,
        404
    );
    assert_ne!(emulator.log()["unexpected"].as_array().unwrap().len(), 0);
}

#[test]
fn metadata_takes_only_the_gates_two_keys_and_shows_in_the_issue() {
    let (_emulator, addr) = start();
    let key = |name: &str| format!("/api/issues/{ISSUE}/metadata/{name}");
    let set = call(
        addr,
        "PUT",
        &key("fogon_rejects_integration"),
        &json!({"value": "2"}).to_string(),
    );
    assert_eq!(set.status, 200);
    call(
        addr,
        "PUT",
        &key("fogon_resume_status"),
        &json!({"value": "in_dev"}).to_string(),
    );
    let issue = get(addr, &format!("/api/issues/{ISSUE}")).body;
    assert_eq!(issue["metadata"]["fogon_rejects_integration"], "2");
    assert_eq!(issue["metadata"]["fogon_resume_status"], "in_dev");
    assert_eq!(
        call(
            addr,
            "PUT",
            &key("fogon_kind"),
            &json!({"value": "x"}).to_string()
        )
        .status,
        400
    );
    assert_eq!(
        call(
            addr,
            "PUT",
            &key("fogon_resume_status"),
            &json!({"value": 1}).to_string()
        )
        .status,
        400
    );
}

#[test]
fn children_are_the_issues_with_this_parent() {
    let (emulator, addr) = start();
    emulator.with_state(|state| {
        state["issues"][1]["parent_issue_id"] =
            Value::String("00000000-0000-4000-8000-000000000101".to_owned());
    });
    let children = get(
        addr,
        "/api/issues/00000000-0000-4000-8000-000000000101/children",
    )
    .body;
    // As the real server answers (contract 1.10.2): the children under `issues`.
    assert_eq!(children["issues"].as_array().unwrap().len(), 1);
    assert_eq!(children["issues"][0]["identifier"], "FOGO-2");
    assert_eq!(
        get(addr, &format!("/api/issues/{UNKNOWN}/children")).status,
        404
    );
    let _ = emulator;
}
