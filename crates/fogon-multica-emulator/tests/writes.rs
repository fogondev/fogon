//! The write operations over real HTTP: state changes, derived fields, business errors and
//! strictness (AC 7 to 12).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::net::SocketAddr;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};
use support::{TOKEN, call, get, seed};

const RUNTIME: &str = "00000000-0000-4000-8000-0000000000a1";
const WORKSPACE: &str = "/api/workspaces/00000000-0000-4000-8000-000000000001";
const AGENT: &str = "/api/agents/00000000-0000-4000-8000-00000000000a";
const FLOW: &str = "00000000-0000-4000-8000-000000000014";
const PROJECT: &str = "/api/projects/00000000-0000-4000-8000-00000000001e";
const UNKNOWN: &str = "00000000-0000-4000-8000-0000000000ff";

struct Fixture {
    emulator: Emulator,
    addr: SocketAddr,
}

impl Fixture {
    fn new() -> Self {
        let emulator = Emulator::start(seed()).expect("the emulator starts");
        let addr = emulator.local_addr();
        Self { emulator, addr }
    }

    fn send(&self, method: &str, path: &str, body: &Value) -> (u16, Value) {
        let answer = call(self.addr, method, path, &body.to_string());
        (answer.status, answer.body)
    }

    fn unexpected(&self) -> usize {
        self.emulator.log()["unexpected"].as_array().unwrap().len()
    }
}

fn agent_body(name: &str) -> Value {
    json!({"name": name, "description": "d", "instructions": "i", "runtime_id": RUNTIME,
        "visibility": "workspace", "max_concurrent_tasks": 1})
}

#[test]
fn an_agent_takes_a_model_on_create_and_on_update() {
    let fx = Fixture::new();
    let mut body = agent_body("Modeled");
    body["model"] = json!("sonnet");
    let (status, created) = fx.send("POST", "/api/agents", &body);
    assert_eq!(status, 201);
    assert_eq!(created["model"], "sonnet");
    let (status, updated) = fx.send("PUT", AGENT, &json!({"model": "sonnet"}));
    assert_eq!(status, 200);
    assert_eq!(updated["model"], "sonnet");
}

fn workflow_body(steps: &Value) -> Value {
    json!({"name": "Flow", "description": "d", "steps": steps})
}

fn is_uuid(value: &Value) -> bool {
    fogon_multica_emulator::ids::is_uuid(value.as_str().unwrap())
}

#[test]
fn ac7_every_write_refuses_a_bad_body_and_keeps_the_state() {
    let fx = Fixture::new();
    let before = fx.emulator.state();
    let bad = json!({"surprise": true});
    let mut count = 0;
    for (method, path) in [
        ("PATCH", WORKSPACE.to_owned()),
        ("POST", "/api/issue-statuses".to_owned()),
        ("POST", "/api/agents".to_owned()),
        ("PUT", AGENT.to_owned()),
        ("POST", "/api/issue-workflows".to_owned()),
        ("PATCH", format!("/api/issue-workflows/{FLOW}")),
        ("POST", "/api/projects".to_owned()),
        ("PUT", PROJECT.to_owned()),
        ("POST", format!("{PROJECT}/workflow")),
        ("POST", format!("{PROJECT}/resources")),
    ] {
        assert_eq!(fx.send(method, &path, &bad).0, 400, "{method} {path}");
        count += 1;
    }
    let (status, _) = fx.send("PUT", AGENT, &json!({"custom_env": {"A": "b"}}));
    assert_eq!(status, 400);
    assert_eq!(fx.emulator.state(), before);
    assert_eq!(fx.unexpected(), count + 1);
}

#[test]
fn ac8_agents_are_created_updated_and_archived() {
    let fx = Fixture::new();
    let (status, created) = fx.send("POST", "/api/agents", &agent_body("New agent"));
    assert_eq!(status, 201);
    assert!(is_uuid(&created["id"]));
    assert_eq!(created["archived_at"], Value::Null);
    assert_eq!(created["custom_env"], json!({}));
    assert_eq!(
        get(fx.addr, "/api/agents").body.as_array().unwrap().len(),
        7
    );

    let (status, updated) = fx.send("PUT", AGENT, &json!({"instructions": "new text"}));
    assert_eq!(status, 200);
    assert_eq!(updated["instructions"], "new text");
    // AC 9: the fields the contract does not list survive.
    assert_eq!(updated["model"], "opus");
    assert_eq!(updated["custom_env"]["EXAMPLE_PLACEHOLDER"], "keep-me");

    let (status, archived) = fx.send("POST", &format!("{AGENT}/archive"), &json!({}));
    assert_eq!(status, 200);
    assert_eq!(archived["archived_at"], "2026-01-01T00:00:00Z");
    assert_eq!(
        get(fx.addr, "/api/agents").body.as_array().unwrap().len(),
        6
    );
    let (status, _) = fx.send("POST", &format!("{AGENT}/archive"), &json!({}));
    assert_eq!(status, 200, "archiving twice is fine");
    let (status, _) = fx.send("PUT", AGENT, &json!({"description": "still editable"}));
    assert_eq!(status, 200);
    assert_eq!(fx.unexpected(), 0);
}

/// A request and the status a valid-but-refused one must get.
type Case = (&'static str, String, Value, u16);

fn registry_and_agent_cases() -> Vec<Case> {
    let none = &json!({});
    vec![
        (
            "PATCH",
            format!("/api/workspaces/{UNKNOWN}"),
            json!({"repos": []}),
            404,
        ),
        (
            "PATCH",
            WORKSPACE.into(),
            json!({"repos": [{"url": "ftp://x"}]}),
            400,
        ),
        (
            "POST",
            "/api/issue-statuses".into(),
            json!({"key": "todo", "name": "T", "category": "started", "color": "#000000"}),
            409,
        ),
        (
            "POST",
            "/api/agents".into(),
            agent_body("Hand architect"),
            409,
        ),
        (
            "POST",
            "/api/agents".into(),
            agent_body("Another")
                .as_object()
                .map(|a| {
                    let mut a = a.clone();
                    a.insert("runtime_id".into(), json!(UNKNOWN));
                    Value::Object(a)
                })
                .unwrap(),
            400,
        ),
        ("PUT", AGENT.into(), json!({"name": "Hand architect"}), 409),
        ("PUT", AGENT.into(), json!({"runtime_id": UNKNOWN}), 400),
        (
            "PUT",
            format!("/api/agents/{UNKNOWN}"),
            json!({"name": "x"}),
            404,
        ),
        (
            "POST",
            format!("/api/agents/{UNKNOWN}/archive"),
            none.clone(),
            404,
        ),
    ]
}

fn workflow_cases() -> Vec<Case> {
    vec![
        (
            "POST",
            "/api/issue-workflows".into(),
            workflow_body(&json!([{"status_key": "nope", "handler": {"type": "none"}}])),
            400,
        ),
        (
            "POST",
            "/api/issue-workflows".into(),
            workflow_body(
                &json!([{"status_key": "in_dev", "handler": {"type": "agent", "id": UNKNOWN}}]),
            ),
            400,
        ),
        (
            "POST",
            "/api/issue-workflows".into(),
            workflow_body(&json!([
                {"status_key": "in_dev", "handler": {"type": "none"}},
                {"status_key": "in_dev", "handler": {"type": "none"}}
            ])),
            400,
        ),
        (
            "POST",
            "/api/issue-workflows".into(),
            workflow_body(
                &json!([{"status_key": "in_dev", "handler": {"type": "none"}, "next_status_key": "nope"}]),
            ),
            400,
        ),
        (
            "PATCH",
            format!("/api/issue-workflows/{UNKNOWN}"),
            workflow_body(&json!([{"status_key": "todo", "handler": {"type": "none"}}])),
            404,
        ),
    ]
}

fn project_cases() -> Vec<Case> {
    let none = &json!({});
    vec![
        (
            "POST",
            "/api/projects".into(),
            json!({"title": "t", "workflow_id": UNKNOWN, "resources": []}),
            400,
        ),
        (
            "PUT",
            format!("/api/projects/{UNKNOWN}"),
            json!({"title": "t"}),
            404,
        ),
        (
            "POST",
            format!("/api/projects/{UNKNOWN}/archive"),
            none.clone(),
            404,
        ),
        (
            "POST",
            format!("{PROJECT}/workflow"),
            json!({"workflow_id": UNKNOWN}),
            400,
        ),
        (
            "POST",
            format!("/api/projects/{UNKNOWN}/workflow"),
            json!({"workflow_id": FLOW}),
            404,
        ),
        (
            "POST",
            format!("{PROJECT}/resources"),
            json!({"resource_type": "github_repo", "resource_ref": {"url": "https://github.com/fogondev/fogon"}}),
            409,
        ),
        (
            "POST",
            format!("/api/projects/{UNKNOWN}/resources"),
            json!({"resource_type": "github_repo", "resource_ref": {"url": "https://x.test/a"}}),
            404,
        ),
        (
            "DELETE",
            format!("{PROJECT}/resources/{UNKNOWN}"),
            none.clone(),
            404,
        ),
        (
            "DELETE",
            format!("/api/projects/{UNKNOWN}/resources/{UNKNOWN}"),
            none.clone(),
            404,
        ),
    ]
}

#[test]
fn ac10_business_errors_are_not_unexpected() {
    let fx = Fixture::new();
    let mut cases = registry_and_agent_cases();
    cases.extend(workflow_cases());
    cases.extend(project_cases());
    let before = fx.emulator.state();
    for (method, path, body, want) in cases {
        assert_eq!(
            fx.send(method, &path, &body).0,
            want,
            "{method} {path} {body}"
        );
    }
    assert_eq!(fx.emulator.state(), before, "refused writes change nothing");
    assert_eq!(fx.unexpected(), 0);
}

#[test]
fn a_member_cannot_change_the_registry() {
    let mut text =
        serde_json::to_string(&get(Fixture::new().addr, "/_emulator/state").body).unwrap();
    text = text
        .replace("<redacted>", TOKEN)
        .replace("\"role\":\"owner\"", "\"role\":\"member\"");
    let emulator = Emulator::start(Seed::from_json(&text).unwrap()).unwrap();
    let answer = call(
        emulator.local_addr(),
        "PATCH",
        WORKSPACE,
        r#"{"repos": []}"#,
    );
    assert_eq!(answer.status, 403);
    assert_eq!(emulator.log()["unexpected"], json!([]));
}

#[test]
fn the_registry_is_trimmed_deduplicated_and_keeps_entries_as_received() {
    let fx = Fixture::new();
    let body = json!({"repos": [
        {"url": " https://github.com/fogondev/fogon ", "description": "added by hand"},
        {"url": "https://github.com/fogondev/fogon"},
        {"url": "git@github.com:fogondev/new.git"},
        {"url": "ssh://git@host/x.git"}
    ]});
    let (status, workspace) = fx.send("PATCH", WORKSPACE, &body);
    assert_eq!(status, 200);
    assert_eq!(
        workspace["repos"],
        json!([
            {"url": "https://github.com/fogondev/fogon", "description": "added by hand"},
            {"url": "git@github.com:fogondev/new.git"},
            {"url": "ssh://git@host/x.git"}
        ])
    );
    let listed = get(fx.addr, "/api/workspaces").body;
    assert_eq!(listed[0]["repos"], workspace["repos"]);
    for bad in ["", "http://", "@host:p", "git@host:", "a b", "plain"] {
        let (status, _) = fx.send("PATCH", WORKSPACE, &json!({"repos": [{"url": bad}]}));
        assert_eq!(status, 400, "{bad:?}");
    }
}

#[test]
fn statuses_are_appended() {
    let fx = Fixture::new();
    let status =
        json!({"key": "review", "name": "Review", "category": "started", "color": "#123abc"});
    let (code, created) = fx.send("POST", "/api/issue-statuses", &status);
    assert_eq!((code, &created), (201, &status));
    let listed = get(fx.addr, "/api/issue-statuses").body;
    assert_eq!(
        listed["statuses"].as_array().unwrap().last().unwrap(),
        &status
    );
}

#[test]
fn ac11_workflows_are_completed_with_todo_done_and_cancelled() {
    let fx = Fixture::new();
    let steps = json!([
        {"status_key": "in_dev", "handler": {"type": "agent", "id": "00000000-0000-4000-8000-00000000000c"}, "instructions": "go", "next_status_key": "integration"},
        {"status_key": "integration", "handler": {"type": "none"}}
    ]);
    let (status, flow) = fx.send("POST", "/api/issue-workflows", &workflow_body(&steps));
    assert_eq!(status, 201);
    assert!(is_uuid(&flow["id"]));
    assert_eq!(flow["is_default"], false);
    assert_eq!(flow["project_ids"], json!([]));
    let keys: Vec<&str> = flow["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["status_key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["todo", "in_dev", "integration", "done", "cancelled"]);
    assert_eq!(flow["steps"][0]["handler"], json!({"type": "none"}));
    assert_eq!(flow["steps"][2]["instructions"], "");
    assert_eq!(flow["steps"][1]["instructions"], "go");

    // An update replaces name, description and steps, and keeps a step the caller already has.
    let id = flow["id"].as_str().unwrap();
    let again = json!([{"status_key": "done", "handler": {"type": "none"}}]);
    let (status, updated) = fx.send(
        "PATCH",
        &format!("/api/issue-workflows/{id}"),
        &json!({"name": "Renamed", "description": "e", "steps": again}),
    );
    assert_eq!(status, 200);
    assert_eq!(updated["name"], "Renamed");
    let keys: Vec<&str> = updated["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["status_key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, ["todo", "done", "cancelled"]);
    assert_eq!(fx.unexpected(), 0);
}

#[test]
fn ac8_projects_are_created_retitled_rebound_archived_and_their_repos_managed() {
    let fx = Fixture::new();
    let (status, flow) = fx.send(
        "POST",
        "/api/issue-workflows",
        &workflow_body(&json!([{"status_key": "todo", "handler": {"type": "none"}}])),
    );
    assert_eq!(status, 201);
    let new_flow = flow["id"].as_str().unwrap().to_owned();

    let repo = |url: &str| json!({"resource_type": "github_repo", "resource_ref": {"url": url}});
    let (status, project) = fx.send(
        "POST",
        "/api/projects",
        &json!({"title": "Second", "workflow_id": new_flow, "resources": [repo("https://x.test/a"), repo("https://x.test/b")]}),
    );
    assert_eq!(status, 201);
    let path = format!("/api/projects/{}", project["id"].as_str().unwrap());
    assert!(is_uuid(&project["id"]));
    let listed = get(fx.addr, &format!("{path}/resources")).body;
    let resources = listed["resources"].as_array().unwrap();
    assert_eq!(resources.len(), 2);
    assert!(resources.iter().all(|r| is_uuid(&r["id"])));
    assert_eq!(resources[1]["resource_ref"]["url"], "https://x.test/b");
    let flows = get(fx.addr, "/api/issue-workflows").body;
    assert_eq!(flows["workflows"][1]["project_ids"], json!([project["id"]]));

    let (status, _) = fx.send("PUT", &path, &json!({"title": "Renamed"}));
    assert_eq!(status, 200);
    let (status, _) = fx.send(
        "POST",
        &format!("{path}/workflow"),
        &json!({"workflow_id": FLOW}),
    );
    assert_eq!(status, 200);
    let flows = get(fx.addr, "/api/issue-workflows").body;
    assert_eq!(flows["workflows"][1]["project_ids"], json!([]));
    assert_eq!(
        flows["workflows"][0]["project_ids"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let projects = get(fx.addr, "/api/projects").body;
    assert_eq!(projects["projects"][1]["title"], "Renamed");

    let (status, added) = fx.send(
        "POST",
        &format!("{path}/resources"),
        &repo("https://x.test/c"),
    );
    assert_eq!(status, 201);
    assert!(is_uuid(&added["id"]));
    let first = resources[0]["id"].as_str().unwrap();
    let (status, body) = fx.send("DELETE", &format!("{path}/resources/{first}"), &json!({}));
    assert_eq!((status, body), (200, json!({})));
    let listed = get(fx.addr, &format!("{path}/resources")).body;
    assert_eq!(listed["resources"].as_array().unwrap().len(), 2);

    let (status, archived) = fx.send("POST", &format!("{path}/archive"), &json!({}));
    assert_eq!(status, 200);
    assert_eq!(archived["archived_at"], "2026-01-01T00:00:00Z");
    assert_eq!(
        get(fx.addr, "/api/projects").body["projects"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        get(fx.addr, &format!("{path}/resources")).status,
        200,
        "its resources stay"
    );
    assert_eq!(fx.unexpected(), 0);
}

#[test]
fn ac12_the_same_requests_give_the_same_ids_and_state() {
    let run = || {
        let fx = Fixture::new();
        fx.send("POST", "/api/agents", &agent_body("A"));
        fx.send("POST", "/api/agents", &agent_body("B"));
        fx.send(
            "POST",
            "/api/projects",
            &json!({"title": "P", "workflow_id": FLOW, "resources": [
                {"resource_type": "github_repo", "resource_ref": {"url": "https://x.test/a"}}]}),
        );
        fx.emulator.state()
    };
    let (first, second) = (run(), run());
    assert_eq!(first, second);
    assert_eq!(
        first["agents"][6]["id"],
        "00000000-0000-4000-8000-0000000f0000"
    );
    assert_eq!(
        first["agents"][7]["id"],
        "00000000-0000-4000-8000-0000000f0001"
    );
}

#[test]
fn the_state_after_writes_starts_an_identical_emulator() {
    let fx = Fixture::new();
    fx.send("POST", "/api/agents", &agent_body("A"));
    let flow = workflow_body(&json!([{"status_key": "in_dev", "handler": {"type": "none"}}]));
    fx.send("POST", "/api/issue-workflows", &flow);
    let mut saved = get(fx.addr, "/_emulator/state").body;
    saved["token"] = json!(TOKEN);
    let second = Emulator::start(Seed::from_json(&saved.to_string()).unwrap()).unwrap();
    assert_eq!(fx.emulator.state(), second.state());
}
