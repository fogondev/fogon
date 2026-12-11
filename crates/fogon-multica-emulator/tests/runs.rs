//! The agent-run endpoints (multica.yaml 1.3.0, D71) over real HTTP: a run finds its issue with
//! the workspace ID, registers wakeups, and moving the issue fires them like Multica does.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::net::SocketAddr;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};
use support::{Answer, TOKEN, exchange, request, seed};

const WS_ID: &str = "00000000-0000-4000-8000-000000000001";
const AUDIT: &str = "00000000-0000-4000-8000-00000000000e";
const INFRA: &str = "00000000-0000-4000-8000-00000000000d";
/// FOGO-2, `in_dev`, with one running AUDIT run.
const ISSUE: &str = "00000000-0000-4000-8000-000000000102";
/// FOGO-3, `done`.
const DONE: &str = "00000000-0000-4000-8000-000000000103";

fn start() -> Emulator {
    Emulator::start(seed()).expect("the emulator starts")
}

/// A request as an agent run sends it: the token and the workspace ID.
fn run_call(addr: SocketAddr, method: &str, path: &str, body: &str) -> Answer {
    let auth = format!("Authorization: Bearer {TOKEN}");
    let ws = format!("X-Workspace-ID: {WS_ID}");
    exchange(addr, &request(method, path, &[&auth, &ws], body)).expect("an answer")
}

fn wake(agent: &str, status: &str) -> String {
    json!({
        "agent_id": agent,
        "condition": {"type": "issue_field", "field": "status", "value": status},
        "instruction": "Reflect.",
        "kind": "event",
        "mode": "once",
        "timezone": "UTC"
    })
    .to_string()
}

fn move_issue(addr: SocketAddr, issue: &str, status: &str) -> Answer {
    let auth = format!("Authorization: Bearer {TOKEN}");
    let body = json!({"status": status}).to_string();
    let path = format!("/_emulator/issues/{issue}/status");
    exchange(addr, &request("POST", &path, &[&auth], &body)).expect("an answer")
}

#[test]
fn a_run_finds_its_issue_and_status_with_the_workspace_id() {
    let emulator = start();
    let addr = emulator.local_addr();
    let tasks = run_call(
        addr,
        "GET",
        &format!("/api/agents/{AUDIT}/tasks?limit=20"),
        "",
    );
    assert_eq!(tasks.status, 200);
    let runs = tasks.body.as_array().unwrap();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0]["issue_id"], ISSUE);
    let issue = run_call(addr, "GET", &format!("/api/issues/{ISSUE}"), "");
    assert_eq!(
        (
            issue.status,
            &issue.body["identifier"],
            &issue.body["status"]
        ),
        (200, &json!("FOGO-2"), &json!("in_dev"))
    );
    // Another workspace ID, another query, an unknown issue.
    let auth = format!("Authorization: Bearer {TOKEN}");
    let foreign = request(
        "GET",
        &format!("/api/issues/{ISSUE}"),
        &[
            &auth,
            "X-Workspace-ID: 00000000-0000-4000-8000-000000000999",
        ],
        "",
    );
    assert_eq!(exchange(addr, &foreign).unwrap().status, 403);
    let query = run_call(
        addr,
        "GET",
        &format!("/api/agents/{AUDIT}/tasks?limit=5"),
        "",
    );
    assert_eq!(query.status, 400);
    let comments = format!("/api/issues/{ISSUE}/comments");
    assert_eq!(
        run_call(addr, "GET", &format!("{comments}?fold=false"), "").body,
        json!([])
    );
    assert_eq!(run_call(addr, "GET", &comments, "").status, 400);
    let missing = run_call(
        addr,
        "GET",
        "/api/issues/00000000-0000-4000-8000-000000000999",
        "",
    );
    assert_eq!(missing.status, 404);
}

#[test]
fn wakeups_are_never_deduplicated_and_are_listed_in_creation_order() {
    let emulator = start();
    let addr = emulator.local_addr();
    let path = format!("/api/issues/{ISSUE}/wakeups");
    assert_eq!(run_call(addr, "GET", &path, "").body, json!([]));
    for _ in 0..2 {
        assert_eq!(
            run_call(addr, "POST", &path, &wake(AUDIT, "done")).status,
            201
        );
    }
    let listed = run_call(addr, "GET", &path, "").body;
    let rows = listed.as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|w| w["agent_id"] == AUDIT
        && w["enabled"] == true
        && w["fire_count"] == 0
        && w["condition"]["value"] == "done"));
    // A body outside the contract, an agent that does not exist.
    let mut extra: Value = serde_json::from_str(&wake(AUDIT, "done")).unwrap();
    extra["mode"] = json!("recurring");
    assert_eq!(
        run_call(addr, "POST", &path, &extra.to_string()).status,
        400
    );
    let stranger = wake("00000000-0000-4000-8000-000000000999", "done");
    assert_eq!(run_call(addr, "POST", &path, &stranger).status, 422);
}

#[test]
fn moving_the_issue_fires_its_wakeups_once_and_queues_a_run_of_each_agent() {
    let emulator = start();
    let addr = emulator.local_addr();
    let path = format!("/api/issues/{ISSUE}/wakeups");
    run_call(addr, "POST", &path, &wake(AUDIT, "ready_for_human"));
    run_call(addr, "POST", &path, &wake(INFRA, "ready_for_human"));
    run_call(addr, "POST", &path, &wake(INFRA, "qa"));
    assert_eq!(
        move_issue(addr, ISSUE, "security_review").body["fired"],
        json!([])
    );
    let done = move_issue(addr, ISSUE, "ready_for_human");
    assert_eq!(done.status, 200);
    let fired = done.body["fired"].as_array().unwrap().clone();
    let agents: Vec<&Value> = fired.iter().map(|run| &run["agent_id"]).collect();
    assert_eq!(agents, [&json!(AUDIT), &json!(INFRA)]);
    for run in &fired {
        assert_eq!(
            (&run["status"], &run["trigger"], &run["instruction"]),
            (&json!("queued"), &json!("wakeup"), &json!("Reflect."))
        );
    }
    // The woken run finds its issue like any run, and a `once` wakeup never fires again.
    let tasks = run_call(
        addr,
        "GET",
        &format!("/api/agents/{AUDIT}/tasks?limit=20"),
        "",
    );
    let woken = tasks
        .body
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["id"] == fired[0]["id"]);
    assert_eq!(woken.unwrap()["issue_id"], ISSUE);
    move_issue(addr, ISSUE, "in_dev");
    assert_eq!(
        move_issue(addr, ISSUE, "ready_for_human").body["fired"],
        json!([])
    );
    let rows = run_call(addr, "GET", &path, "").body;
    let counts: Vec<(&Value, &Value)> = rows
        .as_array()
        .unwrap()
        .iter()
        .map(|w| (&w["enabled"], &w["fire_count"]))
        .collect();
    assert_eq!(
        counts,
        [
            (&json!(false), &json!(1)),
            (&json!(false), &json!(1)),
            (&json!(true), &json!(0))
        ]
    );
    let state = emulator.state();
    assert_eq!(state["issues"][1]["status"], "ready_for_human");
    assert_eq!(state["task_runs"][ISSUE].as_array().unwrap().len(), 3);
}

/// What makes a reflection loop possible: a wakeup on an open issue that already meets the
/// condition fires at once.
#[test]
fn a_wakeup_whose_condition_already_holds_fires_at_once() {
    let emulator = start();
    let addr = emulator.local_addr();
    let path = format!("/api/issues/{ISSUE}/wakeups");
    assert_eq!(
        run_call(addr, "POST", &path, &wake(AUDIT, "in_dev")).status,
        201
    );
    let runs = &emulator.state()["task_runs"][ISSUE];
    let queued: Vec<&Value> = runs
        .as_array()
        .unwrap()
        .iter()
        .filter(|run| run["trigger"] == "wakeup")
        .collect();
    assert_eq!(queued.len(), 1);
    assert_eq!(queued[0]["agent_id"], AUDIT);
}

/// FOGO-127 and FOGO-128, live: closing an issue disables its wakeups before any fires, even
/// one waiting for that very status; one created on a closed issue never fires either.
#[test]
fn closing_an_issue_disables_its_wakeups_without_firing_them() {
    let emulator = start();
    let addr = emulator.local_addr();
    let path = format!("/api/issues/{ISSUE}/wakeups");
    run_call(addr, "POST", &path, &wake(AUDIT, "done"));
    run_call(addr, "POST", &path, &wake(INFRA, "qa"));
    assert_eq!(move_issue(addr, ISSUE, "done").body["fired"], json!([]));
    let rows = run_call(addr, "GET", &path, "").body;
    for wakeup in rows.as_array().unwrap() {
        assert_eq!(
            (&wakeup["enabled"], &wakeup["fire_count"]),
            (&json!(false), &json!(0))
        );
    }
    let closed = format!("/api/issues/{DONE}/wakeups");
    let created = run_call(addr, "POST", &closed, &wake(AUDIT, "done"));
    assert_eq!(created.body["enabled"], false);
    assert_eq!(
        emulator.state()["task_runs"][DONE]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn the_seed_carries_wakeups_and_refuses_bad_ones() {
    let mut doc: Value =
        serde_json::from_str(&std::fs::read_to_string(support::seed_path()).unwrap()).unwrap();
    doc["wakeups"] = json!({ISSUE: [{
        "id": "00000000-0000-4000-8000-000000000201",
        "agent_id": AUDIT,
        "condition": {"type": "issue_field", "field": "status", "value": "qa"},
        "enabled": true,
        "mode": "once"
    }]});
    let emulator = Emulator::start(Seed::from_json(&doc.to_string()).unwrap()).unwrap();
    let fired = move_issue(emulator.local_addr(), ISSUE, "qa").body;
    assert_eq!(fired["fired"].as_array().unwrap().len(), 1);
    doc["wakeups"] = json!({ISSUE: [{"id": "x", "agent_id": "y", "enabled": "no"}]});
    let errors = Seed::from_json(&doc.to_string()).unwrap_err().to_string();
    for problem in ["agent_id", "condition", "enabled"] {
        assert!(errors.contains(problem), "{problem}: {errors}");
    }
}
