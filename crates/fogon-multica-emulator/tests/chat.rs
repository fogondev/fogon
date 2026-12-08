//! The chat operations and the scripted Chief of Staff over real HTTP (emulator 1.4.0).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::net::SocketAddr;

use fogon_multica_emulator::Emulator;
use serde_json::{Value, json};
use support::{call, get, seed};

const SESSION: &str = "00000000-0000-4000-8000-0000000c0001";
const SUB_1: &str = "00000000-0000-4000-8000-0000000d0001";
const SUB_2: &str = "00000000-0000-4000-8000-0000000d0002";
const SUB_3: &str = "00000000-0000-4000-8000-0000000d0003";

struct Fixture {
    emulator: Emulator,
    addr: SocketAddr,
    agent: String,
    project: String,
}

impl Fixture {
    /// The example seed plus one session of five messages and a script of three replies.
    fn new() -> Self {
        let emulator = Emulator::start(seed()).expect("the emulator starts");
        let state = emulator.state();
        let agent = state["agents"][0]["id"].as_str().unwrap().to_owned();
        let project = state["projects"][0]["id"].as_str().unwrap().to_owned();
        let messages: Vec<Value> = (1..=5)
            .map(|n| {
                json!({"id": format!("00000000-0000-4000-8000-0000000b000{n}"),
                    "role": if n % 2 == 1 { "user" } else { "assistant" },
                    "content": format!("message {n}"),
                    "created_at": format!("2026-12-08T10:00:0{n}Z")})
            })
            .collect();
        let (a, p) = (agent.clone(), project.clone());
        emulator.with_state(|state| {
            state["clock"] = json!("2026-12-08T11:00:00Z");
            state["chat_sessions"] = json!([{"id": SESSION, "agent_id": a, "project_id": p,
                "title": "t", "created_at": "2026-12-08T09:00:00Z", "messages": messages}]);
            state["chat_scripts"] = json!({a: [
                {"content": "first", "quick_actions": [{"label": "Yes", "prompt": "yes"}],
                 "quick_actions_after": [{"label": "Late", "prompt": "late"}]},
                {"content": "second", "failure_reason": "boom"},
                {"content": "third"}]});
        });
        let addr = emulator.local_addr();
        Self {
            emulator,
            addr,
            agent,
            project,
        }
    }

    fn call(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let answer = call(self.addr, method, path, &body.to_string());
        (answer.status, answer.body)
    }

    fn get(&self, path: &str) -> (u16, Value) {
        let answer = get(self.addr, path);
        (answer.status, answer.body)
    }

    fn send(&self, text: &str, submission: &str, steer: bool) -> (u16, Value) {
        self.call(
            "POST",
            &format!("/api/chat/sessions/{SESSION}/messages"),
            &json!({"content": text, "submission_id": submission, "steer": steer}),
        )
    }

    fn finish(&self) -> (u16, Value) {
        self.call(
            "POST",
            &format!("/_emulator/chat/sessions/{SESSION}/finish"),
            &json!({}),
        )
    }

    fn task(&self) -> Value {
        self.get(&format!("/api/chat/sessions/{SESSION}/pending-task"))
            .1
    }

    fn unexpected(&self) -> usize {
        self.emulator.log()["unexpected"].as_array().unwrap().len()
    }
}

fn contents(page: &Value) -> Vec<&str> {
    page["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"].as_str().unwrap())
        .collect()
}

#[test]
fn the_current_user_is_answered_and_runtimes_carry_their_owner() {
    let f = Fixture::new();
    let (status, me) = f.get("/api/me");
    assert_eq!(status, 200);
    assert_eq!(me["id"], "00000000-0000-4000-8000-000000000001");
    let runtime = f.emulator.state()["runtimes"][0]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let owner = "00000000-0000-4000-8000-0000000e0001";
    let (status, _) = f.call(
        "POST",
        &format!("/_emulator/runtimes/{runtime}/owner"),
        &json!({"owner_id": owner}),
    );
    assert_eq!(status, 200);
    assert_eq!(f.get("/api/runtimes").1[0]["owner_id"], owner);
    let (status, _) = f.call(
        "POST",
        &format!("/_emulator/runtimes/{runtime}/owner"),
        &json!({"owner_id": "nope"}),
    );
    assert_eq!(status, 400);
}

#[test]
fn a_session_is_created_listed_and_archived_ones_need_status_all() {
    let f = Fixture::new();
    let (status, created) = f.call(
        "POST",
        "/api/chat/sessions",
        &json!({"agent_id": f.agent, "title": "Fogón · demo", "project_id": f.project,
            "ignored": true}),
    );
    assert_eq!(status, 201);
    assert_eq!(created["status"], "active");
    assert_eq!(
        created["creator_id"],
        "00000000-0000-4000-8000-000000000001"
    );
    f.emulator.with_state(|state| {
        state["chat_sessions"][0]["status"] = json!("archived");
    });
    let active = f.get("/api/chat/sessions").1;
    assert_eq!(active.as_array().unwrap().len(), 1);
    let all = f.get("/api/chat/sessions?status=all").1;
    assert_eq!(all.as_array().unwrap().len(), 2);
    assert_eq!(f.get("/api/chat/sessions?status=bogus").0, 400);
}

#[test]
fn create_needs_a_live_agent_and_a_known_project() {
    let f = Fixture::new();
    let unknown = "00000000-0000-4000-8000-0000000000ff";
    assert_eq!(f.call("POST", "/api/chat/sessions", &json!({})).0, 400);
    assert_eq!(
        f.call("POST", "/api/chat/sessions", &json!({"agent_id": unknown}))
            .0,
        404
    );
    assert_eq!(
        f.call(
            "POST",
            "/api/chat/sessions",
            &json!({"agent_id": f.agent, "project_id": unknown})
        )
        .0,
        404
    );
}

#[test]
fn pages_go_from_the_newest_backwards_each_oldest_first() {
    let f = Fixture::new();
    let base = format!("/api/chat/sessions/{SESSION}/messages/page");
    let (status, first) = f.get(&format!("{base}?limit=2"));
    assert_eq!(status, 200);
    assert_eq!(contents(&first), ["message 4", "message 5"]);
    assert_eq!(first["has_more"], true);
    let cursor = &first["next_cursor"];
    let path = format!(
        "{base}?limit=2&before_created_at={}&before_id={}",
        cursor["created_at"].as_str().unwrap().replace(':', "%3A"),
        cursor["id"].as_str().unwrap()
    );
    let second = f.get(&path).1;
    assert_eq!(contents(&second), ["message 2", "message 3"]);
    let cursor = &second["next_cursor"];
    let path = format!(
        "{base}?limit=2&before_created_at={}&before_id={}",
        cursor["created_at"].as_str().unwrap().replace(':', "%3A"),
        cursor["id"].as_str().unwrap()
    );
    let last = f.get(&path).1;
    assert_eq!(contents(&last), ["message 1"]);
    assert_eq!(last["has_more"], false);
    assert!(last.get("next_cursor").is_none());
}

#[test]
fn the_page_refuses_one_cursor_half_and_limits_outside_1_to_100() {
    let f = Fixture::new();
    let base = format!("/api/chat/sessions/{SESSION}/messages/page");
    assert_eq!(f.get(&format!("{base}?before_id={SUB_1}")).0, 400);
    assert_eq!(
        f.get(&format!("{base}?before_created_at=2026-12-08T10:00:01Z"))
            .0,
        400
    );
    assert_eq!(f.get(&format!("{base}?limit=0")).0, 400);
    assert_eq!(f.get(&format!("{base}?limit=101")).0, 400);
    assert_eq!(f.get(&format!("{base}?limit=100")).0, 200);
    assert_eq!(
        f.get("/api/chat/sessions/00000000-0000-4000-8000-0000000000ff/messages/page")
            .0,
        404
    );
}

#[test]
fn a_turn_queues_runs_and_ends_with_the_next_scripted_reply() {
    let f = Fixture::new();
    assert_eq!(f.task().get("task_id"), None);
    let (status, accepted) = f.send("hello", SUB_1, false);
    assert_eq!(status, 201);
    assert_eq!(accepted["queued"], false);
    // Queued at the request that created it, running at the next.
    let task = f.task();
    assert_eq!(task["status"], "running");
    assert_eq!(task["task_id"], accepted["task_id"]);
    let (status, reply) = f.finish();
    assert_eq!(status, 200);
    assert_eq!(reply["content"], "first");
    assert_eq!(reply["role"], "assistant");
    assert_eq!(f.task().get("task_id"), None);
    assert_eq!(f.finish().0, 409);
    assert_eq!(f.unexpected(), 0);
}

#[test]
fn messages_during_a_turn_join_the_next_batch_and_queue_one_task() {
    let f = Fixture::new();
    f.send("one", SUB_1, false);
    f.task();
    let (_, second) = f.send("two", SUB_2, false);
    assert_eq!(second["queued"], true);
    f.finish();
    let after = f.task();
    assert!(after["task_id"].is_string());
    f.finish();
    assert_eq!(f.task().get("task_id"), None);
}

#[test]
fn steer_ends_the_running_turn_and_queues_the_next() {
    let f = Fixture::new();
    f.send("one", SUB_1, false);
    f.task();
    let (status, steered) = f.send("change course", SUB_2, true);
    assert_eq!(status, 201);
    assert_eq!(steered["steered"], true);
    let page = f
        .get(&format!("/api/chat/sessions/{SESSION}/messages/page"))
        .1;
    let all = contents(&page);
    assert!(all.contains(&"first"), "{all:?}");
    assert_eq!(f.task()["status"], "running");
}

#[test]
fn a_replayed_submission_creates_nothing_and_another_payload_is_a_409() {
    let f = Fixture::new();
    let (_, first) = f.send("hello", SUB_1, false);
    let (status, again) = f.send("hello", SUB_1, false);
    assert_eq!((status, &again), (201, &first));
    assert_eq!(f.send("different", SUB_1, false).0, 409);
    let page = f
        .get(&format!("/api/chat/sessions/{SESSION}/messages/page"))
        .1;
    assert_eq!(contents(&page).iter().filter(|c| **c == "hello").count(), 1);
    // The submission id must be a UUID and the content present.
    assert_eq!(f.send("x", "not-a-uuid", false).0, 400);
    assert_eq!(f.send("", SUB_3, false).0, 400);
}

#[test]
fn chips_set_after_the_reply_arrive_at_the_next_read_and_failures_are_carried() {
    let f = Fixture::new();
    f.send("one", SUB_1, false);
    f.task();
    f.finish();
    let page = f
        .get(&format!(
            "/api/chat/sessions/{SESSION}/messages/page?limit=1"
        ))
        .1;
    assert_eq!(page["messages"][0]["quick_actions"][0]["label"], "Late");
    f.send("two", SUB_2, false);
    f.task();
    let (_, reply) = f.finish();
    assert_eq!(reply["failure_reason"], "boom");
    f.send("three", SUB_3, false);
    f.task();
    f.finish();
    // The script is out of steps now: the turn ends with the exhausted failure.
    f.send("four", "00000000-0000-4000-8000-0000000d0004", false);
    f.task();
    let (_, last) = f.finish();
    assert_eq!(last["failure_reason"], "script exhausted");
}

#[test]
fn an_archived_session_still_reads_but_does_not_take_messages() {
    let f = Fixture::new();
    f.emulator.with_state(|state| {
        state["chat_sessions"][0]["status"] = json!("archived");
    });
    assert_eq!(
        f.get(&format!("/api/chat/sessions/{SESSION}/messages/page"))
            .0,
        200
    );
    assert_eq!(f.send("hi", SUB_1, false).0, 409);
}
