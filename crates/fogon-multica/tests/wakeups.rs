//! Contract tests of `IssueWakeups` against a simulated Multica, as an agent run's task token
//! sees it: the shapes are the ones Multica 2026-12 sends and accepts. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::IssueWakeups;
use fogon_multica::{MulticaOrchestrator, Timeouts};
use support::{Reply, Server};

const TOKEN: &str = "mat_run_t0k3n";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const AGENT: &str = "22222222-2222-4222-8222-222222222222";
const OTHER: &str = "55555555-5555-4555-8555-555555555555";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::for_run(url, TOKEN, WS_ID, Timeouts::default()).expect("valid run")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

/// A wakeup as `GET /api/issues/{id}/wakeups` lists it (fields Fogón does not read trimmed).
fn wakeup(agent: &str, field: &str, value: &str, enabled: bool) -> String {
    format!(
        "{{\"id\":\"w-{agent}-{value}\",\"agent_id\":\"{agent}\",\"agent_name\":\"QA\",\
         \"condition\":{{\"field\":\"{field}\",\"type\":\"issue_field\",\"value\":\"{value}\"}},\
         \"enabled\":{enabled},\"fire_count\":0,\"kind\":\"event\",\"mode\":\"once\"}}"
    )
}

fn list(rows: &[String]) -> impl Fn(&support::Recorded) -> Reply + Send + Sync + 'static {
    let body = format!("[{}]", rows.join(","));
    move |request: &support::Recorded| {
        if request.path == format!("/api/issues/{ISSUE}/wakeups") {
            Reply::json(200, &body)
        } else {
            Reply::status(404)
        }
    }
}

#[tokio::test]
async fn a_wakeup_of_the_agent_for_the_status_is_found_even_when_spent() {
    let rows = [
        wakeup(OTHER, "status", "done", true),
        wakeup(AGENT, "status", "qa", true),
        wakeup(AGENT, "status", "done", false),
    ];
    let server = Server::start(list(&rows));
    let multica = adapter(&server.url);
    assert!(
        multica
            .waits_for_status(&id(ISSUE), &id(AGENT), "done")
            .await
            .unwrap()
    );
    assert!(
        !multica
            .waits_for_status(&id(ISSUE), &id(AGENT), "cancelled")
            .await
            .unwrap()
    );
    let sent = &server.requests()[0];
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.header("authorization"), Some("Bearer mat_run_t0k3n"));
}

#[tokio::test]
async fn no_wakeup_is_found_for_another_agent_or_another_field() {
    let rows = [
        wakeup(OTHER, "status", "done", true),
        wakeup(AGENT, "priority", "done", true),
    ];
    let server = Server::start(list(&rows));
    assert!(
        !adapter(&server.url)
            .waits_for_status(&id(ISSUE), &id(AGENT), "done")
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_wakeup_is_created_once_for_the_status_with_the_instruction() {
    let server = Server::start(|_| Reply::json(201, "{\"id\":\"w1\"}"));
    adapter(&server.url)
        .wake_at_status(&id(ISSUE), &id(AGENT), "done", "Reflect on FOGO-116.")
        .await
        .unwrap();
    let sent = &server.requests()[0];
    assert_eq!(sent.method, "POST");
    assert_eq!(sent.path, format!("/api/issues/{ISSUE}/wakeups"));
    let body: serde_json::Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({
            "agent_id": AGENT,
            "condition": {"type": "issue_field", "field": "status", "value": "done"},
            "instruction": "Reflect on FOGO-116.",
            "kind": "event",
            "mode": "once",
            "timezone": "UTC"
        })
    );
}

#[tokio::test]
async fn a_refused_wakeup_is_an_error_that_names_the_operation() {
    let server = Server::start(|_| Reply::status(422));
    let error = adapter(&server.url)
        .wake_at_status(&id(ISSUE), &id(AGENT), "done", "x")
        .await
        .unwrap_err();
    assert!(
        matches!(error, OrchestratorError::Rejected { .. }),
        "{error:?}"
    );
}
