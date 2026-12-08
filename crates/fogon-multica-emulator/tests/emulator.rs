//! The emulator as a library over real HTTP: authentication, the read operations, strictness,
//! the inspection endpoints and the limits of the HTTP layer.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::net::TcpStream;
use std::time::Duration;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};
use support::{TOKEN, call, exchange, get, request, seed};

const WORKSPACE_ID: &str = "00000000-0000-4000-8000-000000000001";
const PROJECT_ID: &str = "00000000-0000-4000-8000-00000000001e";
const ISSUES_QUERY: &str = "/api/issues?workspace_id=00000000-0000-4000-8000-000000000001&project_id=00000000-0000-4000-8000-00000000001e&limit=100&offset=0";

/// Every operation of the contract with a valid path, for the authentication tests.
const ENDPOINTS: [(&str, &str); 30] = [
    ("GET", "/api/workspaces"),
    (
        "GET",
        "/api/agents/00000000-0000-4000-8000-00000000000e/tasks?limit=20",
    ),
    ("GET", "/api/issues/00000000-0000-4000-8000-000000000102"),
    (
        "GET",
        "/api/issues/00000000-0000-4000-8000-000000000102/comments?fold=false",
    ),
    (
        "GET",
        "/api/issues/00000000-0000-4000-8000-000000000102/wakeups",
    ),
    (
        "POST",
        "/api/issues/00000000-0000-4000-8000-000000000102/wakeups",
    ),
    ("GET", ISSUES_QUERY),
    (
        "GET",
        "/api/issues/00000000-0000-4000-8000-000000000101/task-runs",
    ),
    (
        "GET",
        "/api/issues/00000000-0000-4000-8000-000000000101/timeline",
    ),
    (
        "PATCH",
        "/api/workspaces/00000000-0000-4000-8000-000000000001",
    ),
    ("GET", "/api/issue-statuses"),
    ("POST", "/api/issue-statuses"),
    ("GET", "/api/runtimes"),
    ("GET", "/api/agents"),
    ("POST", "/api/agents"),
    ("PUT", "/api/agents/00000000-0000-4000-8000-00000000000a"),
    (
        "POST",
        "/api/agents/00000000-0000-4000-8000-00000000000a/archive",
    ),
    ("GET", "/api/issue-workflows"),
    ("POST", "/api/issue-workflows"),
    (
        "PATCH",
        "/api/issue-workflows/00000000-0000-4000-8000-000000000014",
    ),
    ("GET", "/api/projects"),
    ("POST", "/api/projects"),
    ("PUT", "/api/projects/00000000-0000-4000-8000-00000000001e"),
    (
        "POST",
        "/api/projects/00000000-0000-4000-8000-00000000001e/archive",
    ),
    (
        "POST",
        "/api/projects/00000000-0000-4000-8000-00000000001e/workflow",
    ),
    (
        "GET",
        "/api/projects/00000000-0000-4000-8000-00000000001e/resources",
    ),
    (
        "POST",
        "/api/projects/00000000-0000-4000-8000-00000000001e/resources",
    ),
    (
        "DELETE",
        "/api/projects/00000000-0000-4000-8000-00000000001e/resources/00000000-0000-4000-8000-000000000028",
    ),
    ("GET", "/_emulator/state"),
    ("GET", "/_emulator/log"),
];

fn start() -> Emulator {
    Emulator::start(seed()).expect("the emulator starts")
}

#[test]
fn ac1_ac2_the_config_is_public_and_the_socket_is_loopback() {
    let emulator = start();
    assert!(emulator.url().starts_with("http://127.0.0.1:"));
    assert!(emulator.local_addr().ip().is_loopback());
    let answer = exchange(
        emulator.local_addr(),
        &request("GET", "/api/config", &[], ""),
    )
    .unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, json!({"server_version": "0.11.1"}));
}

#[test]
fn a_seed_without_a_version_answers_an_empty_config() {
    let text = json!({"token": "t", "workspace": {"id": "00000000-0000-4000-8000-000000000001", "slug": "w"},
        "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}]});
    let emulator = Emulator::start(Seed::from_json(&text.to_string()).unwrap()).unwrap();
    let answer = exchange(
        emulator.local_addr(),
        &request("GET", "/api/config", &[], ""),
    )
    .unwrap();
    assert_eq!(answer.body, json!({}));
}

#[test]
fn ac4_every_endpoint_but_the_config_needs_the_token() {
    let emulator = start();
    let addr = emulator.local_addr();
    let wrong = "Authorization: Bearer another_token";
    for (method, path) in ENDPOINTS {
        let none = exchange(
            addr,
            &request(method, path, &["X-Workspace-Slug: fogondev"], ""),
        )
        .unwrap();
        assert_eq!(none.status, 401, "{method} {path} without a token");
        let other = exchange(
            addr,
            &request(method, path, &[wrong, "X-Workspace-Slug: fogondev"], ""),
        )
        .unwrap();
        assert_eq!(other.status, 401, "{method} {path} with another token");
        assert_eq!(other.body, json!({"error": "unauthorized"}));
    }
    let list = get(addr, "/api/workspaces");
    assert_eq!(list.status, 200);
    let rows = list.body.as_array().unwrap();
    assert_eq!(rows[0]["slug"], "fogondev");
    assert_eq!(rows[0]["repos"].as_array().unwrap().len(), 3);
    assert_eq!(rows[0]["repos"][0]["description"], "added by hand");
    assert_eq!(rows[1]["slug"], "other");
    assert_eq!(rows[1]["repos"], json!([]));
}

#[test]
fn ac5_the_workspace_header_is_required_and_must_name_the_stateful_workspace() {
    let emulator = start();
    let addr = emulator.local_addr();
    let auth = format!("Authorization: Bearer {TOKEN}");
    for (method, path) in ENDPOINTS
        .iter()
        .filter(|(_, path)| !path.starts_with("/_emulator") && *path != "/api/workspaces")
    {
        let missing = exchange(addr, &request(method, path, &[&auth], "")).unwrap();
        assert_eq!(missing.status, 400, "{method} {path} without a slug");
        for slug in ["other", "nobody"] {
            let header = format!("X-Workspace-Slug: {slug}");
            let foreign = exchange(addr, &request(method, path, &[&auth, &header], "")).unwrap();
            assert_eq!(foreign.status, 403, "{method} {path} with slug {slug}");
            assert_eq!(
                foreign.body,
                json!({"error": "not a member of this workspace"})
            );
        }
    }
    // The workspace list ignores the header.
    let list = exchange(addr, &request("GET", "/api/workspaces", &[&auth], "")).unwrap();
    assert_eq!(list.status, 200);
}

#[test]
fn the_read_operations_serve_the_seed() {
    let emulator = start();
    let addr = emulator.local_addr();
    let statuses = get(addr, "/api/issue-statuses").body;
    assert_eq!(statuses["statuses"].as_array().unwrap().len(), 14);
    assert_eq!(get(addr, "/api/runtimes").body[0]["name"], "Claude (m1)");
    let agents = get(addr, "/api/agents").body;
    assert_eq!(agents.as_array().unwrap().len(), 6);
    assert_eq!(
        agents[1]["model"], "opus",
        "fields the contract does not list are kept"
    );
    let workflows = get(addr, "/api/issue-workflows").body;
    assert_eq!(
        workflows["workflows"][0]["project_ids"],
        json!(["00000000-0000-4000-8000-00000000001e"])
    );
    let projects = get(addr, "/api/projects").body;
    assert_eq!(projects["projects"][0]["title"], "fogon");
    let resources = get(
        addr,
        "/api/projects/00000000-0000-4000-8000-00000000001e/resources",
    )
    .body;
    assert_eq!(resources["resources"].as_array().unwrap().len(), 2);
    let missing = get(
        addr,
        "/api/projects/00000000-0000-4000-8000-0000000000ff/resources",
    );
    assert_eq!(missing.status, 404);
}

#[test]
fn archived_agents_and_projects_are_not_listed() {
    let mut text: Value =
        serde_json::from_str(&std::fs::read_to_string(support::seed_path()).unwrap()).unwrap();
    text["agents"][0]["archived_at"] = json!("2026-01-01T00:00:00Z");
    text["projects"][0]["archived_at"] = json!("2026-01-01T00:00:00Z");
    let emulator = Emulator::start(Seed::from_json(&text.to_string()).unwrap()).unwrap();
    let addr = emulator.local_addr();
    assert_eq!(get(addr, "/api/agents").body.as_array().unwrap().len(), 5);
    assert_eq!(get(addr, "/api/projects").body["projects"], json!([]));
    // An archived project keeps its binding and its resources.
    let flows = get(addr, "/api/issue-workflows").body;
    assert_eq!(
        flows["workflows"][0]["project_ids"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn ac6_what_is_outside_the_contract_answers_501_and_is_listed_as_unexpected() {
    let emulator = start();
    let addr = emulator.local_addr();
    let project = "/api/projects/00000000-0000-4000-8000-00000000001e";
    for (method, path) in [
        ("GET", "/api/inbox"),
        ("DELETE", "/api/agents"),
        ("GET", "/api/agents?include_archived=true"),
        ("DELETE", project),
    ] {
        let answer = call(addr, method, path, "");
        assert_eq!(answer.status, 501, "{method} {path}");
        assert_eq!(
            answer.body["error"],
            format!("not in the contract: {method} {path}")
        );
    }
    let log = get(addr, "/_emulator/log").body;
    assert_eq!(log["unexpected"].as_array().unwrap().len(), 4);
    assert_eq!(
        log["unexpected"][3],
        format!("501 DELETE {project}: not in the contract: DELETE {project}")
    );
}

#[test]
fn invalid_write_bodies_answer_400_and_change_nothing() {
    let emulator = start();
    let addr = emulator.local_addr();
    let before = emulator.state();
    let agent = "/api/agents/00000000-0000-4000-8000-00000000000a";
    for (method, path, body) in [
        ("POST", "/api/agents", "not json"),
        ("POST", "/api/agents", "[]"),
        ("POST", "/api/agents", r#"{"name": "x"}"#),
        ("PUT", agent, r#"{"custom_env": {}}"#),
        ("PUT", agent, "{}"),
        (
            "POST",
            "/api/issue-statuses",
            r##"{"key": "A", "name": "n", "category": "started", "color": "#000000"}"##,
        ),
        (
            "PATCH",
            "/api/workspaces/00000000-0000-4000-8000-000000000001",
            r#"{"repos": [{"url": 1}]}"#,
        ),
        (
            "POST",
            "/api/projects",
            r#"{"title": "t", "workflow_id": "x", "resources": []}"#,
        ),
    ] {
        let answer = call(addr, method, path, body);
        assert_eq!(
            answer.status, 400,
            "{method} {path} {body}: {:?}",
            answer.body
        );
    }
    assert_eq!(emulator.state(), before, "nothing changed");
    assert_eq!(emulator.log()["unexpected"].as_array().unwrap().len(), 8);
}

#[test]
fn ac13_the_state_and_the_log_never_hold_the_token() {
    let emulator = start();
    let addr = emulator.local_addr();
    let wrong = request(
        "GET",
        "/api/agents",
        &[
            "Authorization: Bearer wrong_value_123",
            "X-Workspace-Slug: fogondev",
        ],
        "",
    );
    assert_eq!(exchange(addr, &wrong).unwrap().status, 401);
    get(addr, "/api/agents");
    for text in [
        get(addr, "/_emulator/state").body.to_string(),
        get(addr, "/_emulator/log").body.to_string(),
    ] {
        assert!(
            !text.contains(TOKEN) && !text.contains("wrong_value_123"),
            "{text}"
        );
        assert!(!text.to_lowercase().contains("authorization"), "{text}");
    }
    assert_eq!(emulator.state()["token"], "<redacted>");
    let log = emulator.log();
    assert_eq!(
        log["requests"][0],
        json!({"method": "GET", "path": "/api/agents", "status": 401, "body": ""})
    );
    assert_eq!(
        log["requests"].as_array().unwrap().len(),
        2,
        "inspection requests are not logged"
    );
}

#[test]
fn the_saved_state_starts_an_identical_emulator_with_the_token_put_back() {
    let first = start();
    let mut saved = get(first.local_addr(), "/_emulator/state").body;
    saved["token"] = json!(TOKEN);
    let second = Emulator::start(Seed::from_json(&saved.to_string()).unwrap()).unwrap();
    assert_eq!(first.state(), second.state());
    assert_eq!(
        get(second.local_addr(), "/api/agents").body[1]["custom_env"]["EXAMPLE_PLACEHOLDER"],
        "keep-me"
    );
}

#[test]
fn ac14_the_http_layer_refuses_what_is_too_big_and_keeps_serving() {
    let emulator = start();
    let addr = emulator.local_addr();
    let big_body = vec![b'x'; 9 * 1024 * 1024];
    let head = format!(
        "POST /api/agents HTTP/1.1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        big_body.len()
    );
    let mut huge = head.into_bytes();
    huge.extend_from_slice(&big_body);
    assert_eq!(exchange(addr, &huge).unwrap().status, 413);
    assert_eq!(get(addr, "/api/config").status, 200);

    let filler = "a".repeat(70 * 1024);
    let long_head = request("GET", "/api/agents", &[&format!("X-Filler: {filler}")], "");
    assert_eq!(exchange(addr, &long_head).unwrap().status, 431);
    assert_eq!(get(addr, "/api/config").status, 200);

    let chunked = request("POST", "/api/agents", &["Transfer-Encoding: chunked"], "");
    assert_eq!(exchange(addr, &chunked).unwrap().status, 400);
    let bad_length = b"GET /api/agents HTTP/1.1\r\nContent-Length: ten\r\n\r\n";
    assert_eq!(exchange(addr, bad_length).unwrap().status, 400);
    assert_eq!(exchange(addr, b"nonsense\r\n\r\n").unwrap().status, 400);
    assert_eq!(get(addr, "/api/config").status, 200);
}

#[test]
fn ac14b_the_65th_connection_gets_503_until_one_is_released() {
    let emulator = start();
    let addr = emulator.local_addr();
    let mut held: Vec<TcpStream> = (0..64).map(|_| TcpStream::connect(addr).unwrap()).collect();
    // Let the accept loop count them all.
    std::thread::sleep(Duration::from_millis(300));
    let mut extra = TcpStream::connect(addr).unwrap();
    extra
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    let busy = support::read_answer(&mut extra).unwrap();
    assert_eq!(busy.status, 503);
    assert_eq!(busy.body, json!({"error": "busy"}));

    held.pop();
    let mut served = None;
    for _ in 0..50 {
        let answer = exchange(addr, &request("GET", "/api/config", &[], "")).unwrap();
        if answer.status == 200 {
            served = Some(answer);
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(served.unwrap().body["server_version"], "0.11.1");
}

#[test]
fn a_client_that_goes_away_without_a_request_is_ignored() {
    let emulator = start();
    drop(TcpStream::connect(emulator.local_addr()).unwrap());
    let partial = TcpStream::connect(emulator.local_addr()).unwrap();
    drop(partial);
    assert_eq!(get(emulator.local_addr(), "/api/config").status, 200);
}

#[test]
fn with_state_changes_the_state_and_keeps_the_log_and_the_token() {
    let emulator = start();
    let addr = emulator.local_addr();
    get(addr, "/api/agents");
    emulator.with_state(|state| {
        state["workspace"]["repos"] = json!([{"url": "https://github.com/fogondev/new"}]);
    });
    let repos = get(addr, "/api/workspaces").body[0]["repos"].clone();
    assert_eq!(repos, json!([{"url": "https://github.com/fogondev/new"}]));
    assert_eq!(emulator.log()["requests"].as_array().unwrap().len(), 2);
    assert_eq!(emulator.state()["token"], "<redacted>");
}

#[test]
#[should_panic(expected = "with_state: the changed state is not a seed")]
fn with_state_panics_when_the_changed_state_is_not_a_valid_seed() {
    start().with_state(|state| state["agents"] = json!([{"id": "nope"}]));
}

// ---- issues, runs and timelines (FOGO-45) ----

fn issues_path(workspace: &str, project: &str, offset: &str) -> String {
    format!("/api/issues?workspace_id={workspace}&project_id={project}&limit=100&offset={offset}")
}

/// A seed with `many` issues in the project and three in another one.
fn crowded_seed(many: usize) -> Seed {
    let mut text: Value =
        serde_json::from_str(&std::fs::read_to_string(support::seed_path()).unwrap()).unwrap();
    let other = "00000000-0000-4000-8000-0000000000aa";
    text["projects"]
        .as_array_mut()
        .unwrap()
        .push(json!({"id": other, "title": "other", "workflow_id": null, "archived_at": null}));
    text["task_runs"] = json!({});
    text["timelines"] = json!({});
    let issues: Vec<Value> = (0..many + 3)
        .map(|n| {
            let project = if n < many { PROJECT_ID } else { other };
            json!({"id": format!("00000000-0000-4000-8000-{:012x}", 0x1000 + n),
                   "identifier": format!("MANY-{n}"), "project_id": project, "status": "todo",
                   "updated_at": "2026-01-01T00:00:00Z", "title": "kept"})
        })
        .collect();
    text["issues"] = Value::Array(issues);
    Seed::from_json(&text.to_string()).unwrap()
}

fn unexpected(emulator: &Emulator) -> usize {
    emulator.log()["unexpected"].as_array().unwrap().len()
}

#[test]
fn e2_issues_are_paged_in_seed_order_by_project() {
    let emulator = Emulator::start(crowded_seed(150)).unwrap();
    let addr = emulator.local_addr();
    let first = get(addr, &issues_path(WORKSPACE_ID, PROJECT_ID, "0")).body;
    assert_eq!(first["issues"].as_array().unwrap().len(), 100);
    assert_eq!(first["issues"][0]["identifier"], "MANY-0");
    assert_eq!(first["issues"][0]["title"], "kept");
    assert_eq!(
        (&first["has_more"], &first["total"], &first["offset"]),
        (&json!(true), &json!(150), &json!(0))
    );
    let second = get(addr, &issues_path(WORKSPACE_ID, PROJECT_ID, "100")).body;
    assert_eq!(second["issues"].as_array().unwrap().len(), 50);
    assert_eq!(second["issues"][0]["identifier"], "MANY-100");
    assert_eq!(second["has_more"], false);
    let unknown = get(
        addr,
        &issues_path(WORKSPACE_ID, "00000000-0000-4000-8000-0000000000bb", "0"),
    )
    .body;
    assert_eq!(unknown["issues"], json!([]));
    assert_eq!(unknown["has_more"], false);
    // An offset past the end, or the biggest allowed, is an empty page and never a panic.
    for offset in ["150", "9999999999"] {
        let past = get(addr, &issues_path(WORKSPACE_ID, PROJECT_ID, offset)).body;
        assert_eq!(past["issues"], json!([]), "{offset}");
    }
    assert_eq!(unexpected(&emulator), 0);
}

#[test]
fn e3_a_query_outside_the_contract_is_400_and_another_workspace_is_403() {
    let emulator = start();
    let addr = emulator.local_addr();
    let good = format!("workspace_id={WORKSPACE_ID}&project_id={PROJECT_ID}&limit=100&offset=0");
    let bad = [
        String::new(),
        format!("workspace_id={WORKSPACE_ID}&project_id={PROJECT_ID}&limit=100"),
        format!("{good}&extra=1"),
        format!("{good}&offset=1"),
        good.replace("limit=100", "limit=50"),
        good.replace("offset=0", "offset=-1"),
        good.replace("offset=0", "offset=01"),
        good.replace("offset=0", "offset=12345678901"),
        good.replace(PROJECT_ID, "not-a-uuid"),
        good.replace("-8000-00000000001e", "-8000-00000000001E"),
        good.replace("limit=100", "limit=%31%30%30"),
    ];
    for (count, query) in bad.iter().enumerate() {
        let answer = get(addr, &format!("/api/issues?{query}"));
        assert_eq!(answer.status, 400, "{query}");
        assert_eq!(
            answer.body["error"], "the query does not follow listIssues in the contract",
            "a fixed reason, never the query"
        );
        assert_eq!(unexpected(&emulator), count + 1);
    }
    let before = unexpected(&emulator);
    let foreign = get(
        addr,
        &issues_path("00000000-0000-4000-8000-000000000002", PROJECT_ID, "0"),
    );
    assert_eq!(foreign.status, 403);
    assert_eq!(unexpected(&emulator), before);
}

#[test]
fn e4_runs_are_returned_as_seeded_and_unknown_issues_are_404() {
    let emulator = start();
    let addr = emulator.local_addr();
    let issue = "/api/issues/00000000-0000-4000-8000-000000000101/task-runs";
    let runs = get(addr, issue).body;
    assert_eq!(runs.as_array().unwrap().len(), 3);
    assert_eq!(runs[0]["usage"][0]["model"], "claude-opus-5-5");
    assert_eq!(runs[0]["usage"][0]["cache_read_tokens"], 910_000);
    assert_eq!(
        get(
            addr,
            "/api/issues/00000000-0000-4000-8000-0000000000ee/task-runs"
        )
        .status,
        404
    );
    // A seeded issue with no runs, and `usage: null`, as seeded.
    emulator.with_state(|state| {
        state["task_runs"] = json!({});
        state["issues"][0]["extra_field"] = json!("kept");
    });
    assert_eq!(get(addr, issue).body, json!([]));
    emulator.with_state(|state| {
        state["task_runs"] = json!({"00000000-0000-4000-8000-000000000101": [{
            "id": "00000000-0000-4000-8000-0000000000c1", "issue_id": "00000000-0000-4000-8000-000000000101",
            "status": "queued", "created_at": "2026-01-02T00:00:00Z", "usage": null, "unknown": [1]}]});
    });
    let queued = get(addr, issue).body;
    assert_eq!(
        (&queued[0]["usage"], &queued[0]["unknown"]),
        (&Value::Null, &json!([1]))
    );
    let query = get(addr, &format!("{issue}?x=1"));
    assert_eq!(query.status, 501);
}

#[test]
fn e5_the_timeline_is_a_bare_array_and_the_header_follows_the_seed() {
    let emulator = start();
    let addr = emulator.local_addr();
    let path = |n: u32| format!("/api/issues/00000000-0000-4000-8000-00000000010{n}/timeline");
    let first = get(addr, &path(1));
    assert_eq!(first.body.as_array().unwrap().len(), 9);
    assert_eq!(first.body[4]["type"], "comment");
    assert_eq!(
        first.header("x-timeline-truncated"),
        None,
        "an empty value sends no header"
    );
    assert_eq!(
        get(addr, &path(2)).header("x-timeline-truncated"),
        None,
        "no key, no header"
    );
    assert_eq!(
        get(addr, &path(3)).header("x-timeline-truncated"),
        Some("activity")
    );
    assert_eq!(
        get(
            addr,
            "/api/issues/00000000-0000-4000-8000-0000000000ee/timeline"
        )
        .status,
        404
    );
    for value in ["comment", "activity,comment"] {
        emulator.with_state(|state| {
            state["timelines"]["00000000-0000-4000-8000-000000000101"]["truncated"] = json!(value);
        });
        assert_eq!(
            get(addr, &path(1)).header("x-timeline-truncated"),
            Some(value)
        );
    }
    let before = unexpected(&emulator);
    let limited = get(addr, &format!("{}?limit=10", path(1)));
    assert_eq!(limited.status, 501);
    assert_eq!(limited.header("x-timeline-truncated"), None);
    assert_eq!(unexpected(&emulator), before + 1);
}

#[test]
fn e7_an_invalid_seed_names_every_problem_by_path() {
    let mut seed: Value =
        serde_json::from_str(&std::fs::read_to_string(support::seed_path()).unwrap()).unwrap();
    let issue = "00000000-0000-4000-8000-000000000101";
    seed["issues"][1]["status"] = json!("nope");
    seed["issues"][1]["identifier"] = json!("FOGO-1");
    seed["issues"][2]["project_id"] = json!("00000000-0000-4000-8000-0000000000bb");
    seed["task_runs"]["00000000-0000-4000-8000-0000000000ee"] = json!([]);
    seed["task_runs"][issue][0]["issue_id"] = json!("00000000-0000-4000-8000-000000000102");
    seed["task_runs"][issue][1]["usage"][0]["input_tokens"] = json!(-1);
    seed["task_runs"][issue][1]["usage"][0]["output_tokens"] = json!(1.5);
    seed["task_runs"][issue][2]["id"] = json!("00000000-0000-4000-8000-000000000101");
    seed["timelines"][issue]["entries"][0]["id"] = json!("not-a-uuid");
    seed["timelines"][issue]["entries"][1]["details"] = json!({"from": "a"});
    seed["timelines"][issue]["truncated"] = json!("everything");
    let errors = Seed::from_json(&seed.to_string()).unwrap_err();
    let lines = errors.lines();
    let at = "00000000-0000-4000-8000-000000000101";
    for want in [
        "seed: issues[1].status: not in the status catalog".to_owned(),
        "seed: issues[1].identifier: duplicate identifier".to_owned(),
        "seed: issues[2].project_id: not a seeded project".to_owned(),
        "seed: task_runs.00000000-0000-4000-8000-0000000000ee: not a seeded issue".to_owned(),
        format!("seed: task_runs.{at}[0].issue_id: must equal the key of the list"),
        format!("seed: task_runs.{at}[1].usage[0].input_tokens: must be a non-negative integer"),
        format!("seed: task_runs.{at}[1].usage[0].output_tokens: must be a non-negative integer"),
        format!("seed: task_runs.{at}[2].id: duplicate ID"),
        format!("seed: timelines.{at}.entries[0].id: not a UUID"),
        format!("seed: timelines.{at}.entries[1].details.to: must be a non-empty string"),
        format!(
            "seed: timelines.{at}.truncated: must be empty, activity, comment or activity,comment"
        ),
    ] {
        assert!(lines.contains(&want), "{want} in {lines:#?}");
    }
    assert!(
        lines
            .iter()
            .all(|line| !line.contains("mul_placeholder_token"))
    );
}

#[test]
fn e8_a_seed_without_the_new_keys_still_loads_and_the_state_round_trips() {
    let mut old: Value =
        serde_json::from_str(&std::fs::read_to_string(support::seed_path()).unwrap()).unwrap();
    for key in ["issues", "task_runs", "timelines"] {
        old.as_object_mut().unwrap().remove(key);
    }
    let emulator = Emulator::start(Seed::from_json(&old.to_string()).unwrap()).unwrap();
    let state = emulator.state();
    assert_eq!(
        (&state["issues"], &state["task_runs"], &state["timelines"]),
        (&json!([]), &json!({}), &json!({}))
    );
    let addr = emulator.local_addr();
    assert_eq!(
        get(addr, &issues_path(WORKSPACE_ID, PROJECT_ID, "0")).body["total"],
        0
    );
    // A state with the new keys is a seed again, and gives the same state.
    let full = Emulator::start(seed()).unwrap();
    let mut saved = full.state();
    saved["token"] = json!(TOKEN);
    let again = Emulator::start(Seed::from_json(&saved.to_string()).unwrap()).unwrap();
    assert_eq!(again.state(), full.state());
    assert_eq!(full.state()["issues"].as_array().unwrap().len(), 3);
}
