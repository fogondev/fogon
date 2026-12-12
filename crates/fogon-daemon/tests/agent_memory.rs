//! The proposals for agent memory (S10, D146): `GET /v1/agents/{agent}/memory/proposals` and the
//! decisions on them. Nothing reaches an agent space until a person approves it here.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

mod common;

use std::fs;
use std::time::{Duration, Instant};

use brasa_core::application::ports::{MemoryStore as _, NewProposal, Query};
use brasa_core::domain::{AgentId, ProfileId, SpaceId, TaskId, Timestamp};
use brasa_sqlite::SqliteStore;
use common::{Daemon, Home};
use serde_json::{Value, json};

const FACTORY: &str = "orchestrator:
  mode: local
  runtime:
    launcher: host
    max_concurrent: 1
providers: [claude-code]
agent_profiles:
  - name: frontier
    provider: claude-code
    model: opus
projects:
  - name: demo
    repos:
      - url: https://github.com/example/demo
        home: true
    agent_profile: frontier
";

const SPACE: &str = "default/agents/reviewer";

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Runtime::new().unwrap().block_on(future)
}

fn memory_db(home: &Home) -> std::path::PathBuf {
    home.dir.path().join(".fogon/brasa/memory.db")
}

/// A home whose memory already holds `texts` as proposals for the agent `reviewer`.
fn home_with_proposals(texts: &[&str]) -> Home {
    let home = Home::new();
    fs::write(home.factory(), FACTORY).unwrap();
    let path = memory_db(&home);
    block_on(async {
        let store = SqliteStore::open(&path).await.unwrap();
        for text in texts {
            store
                .add_proposal(NewProposal {
                    space: SpaceId::new(SPACE).unwrap(),
                    profile: ProfileId::new("team").unwrap(),
                    agent: AgentId::new("demo").unwrap(),
                    task: Some(TaskId::new("DEMO-1").unwrap()),
                    text: (*text).to_owned(),
                    at: Timestamp::from_unix(1_700_000_000),
                })
                .await
                .unwrap();
        }
        store.close().await;
    });
    home
}

fn started(texts: &[&str]) -> (Home, Daemon) {
    let home = home_with_proposals(texts);
    let daemon = home.start(&[]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while daemon.get("/v1/agent-templates", &[]).status != 200 {
        assert!(Instant::now() < deadline, "the agents were never served");
        std::thread::sleep(Duration::from_millis(50));
    }
    let created = daemon.post("/v1/agents", &json!({"name": "reviewer"}), &[]);
    assert_eq!(created.status, 201, "{}", created.body);
    (home, daemon)
}

fn pending(daemon: &Daemon) -> Vec<Value> {
    let reply = daemon.get("/v1/agents/reviewer/memory/proposals", &[]);
    assert_eq!(reply.status, 200, "{}", reply.body);
    reply.json()["proposals"].as_array().unwrap().clone()
}

fn entries(home: &Home) -> Vec<String> {
    block_on(async {
        let store = SqliteStore::open(&memory_db(home)).await.unwrap();
        let found = store
            .find(&Query::space(SpaceId::new(SPACE).unwrap(), 100))
            .await
            .unwrap();
        found.into_iter().map(|e| e.text).collect()
    })
}

#[test]
fn the_pending_proposals_of_an_agent_are_listed_with_the_ticket_they_came_from() {
    let (_home, daemon) = started(&["Check the migration plan first.", "Prefer short commits."]);
    let listed = pending(&daemon);
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0]["text"], "Check the migration plan first.");
    assert_eq!(listed[0]["agent"], "reviewer");
    assert_eq!(listed[0]["ticket"], "DEMO-1");
    assert!(listed[0]["id"].as_i64().is_some());
    assert!(
        listed[0]["created_at"]
            .as_str()
            .unwrap()
            .starts_with("2023-11-14"),
        "{}",
        listed[0]
    );
}

#[test]
fn approving_moves_the_proposal_into_the_agent_space_and_rejecting_discards_it() {
    let (home, daemon) = started(&["Check the migration plan first.", "Prefer short commits."]);
    let ids: Vec<i64> = pending(&daemon)
        .iter()
        .map(|p| p["id"].as_i64().unwrap())
        .collect();
    assert_eq!(entries(&home).len(), 0, "nothing before a person decides");

    let approved = daemon.post(
        &format!("/v1/agents/reviewer/memory/proposals/{}/approve", ids[0]),
        &json!({}),
        &[],
    );
    assert_eq!(approved.status, 204, "{}", approved.body);
    let rejected = daemon.post(
        &format!("/v1/agents/reviewer/memory/proposals/{}/reject", ids[1]),
        &json!({}),
        &[],
    );
    assert_eq!(rejected.status, 204, "{}", rejected.body);

    assert_eq!(pending(&daemon).len(), 0);
    assert_eq!(entries(&home), ["Check the migration plan first."]);
}

#[test]
fn a_decided_or_unknown_proposal_or_agent_is_not_found() {
    let (_home, daemon) = started(&["Check the migration plan first."]);
    let id = pending(&daemon)[0]["id"].as_i64().unwrap();
    let approve = |agent: &str, id: i64| {
        daemon.post(
            &format!("/v1/agents/{agent}/memory/proposals/{id}/approve"),
            &json!({}),
            &[],
        )
    };
    assert_eq!(approve("reviewer", id).status, 204);
    assert_eq!(approve("reviewer", id).status, 404, "decided once");
    assert_eq!(approve("reviewer", 9999).status, 404);
    assert_eq!(approve("nobody", id).status, 404, "no such agent");
    assert_eq!(
        daemon.get("/v1/agents/nobody/memory/proposals", &[]).status,
        404
    );
    let rejected = daemon.post(
        &format!("/v1/agents/reviewer/memory/proposals/{id}/reject"),
        &json!({}),
        &[],
    );
    assert_eq!(rejected.status, 404);
    let bad = daemon.post(
        "/v1/agents/reviewer/memory/proposals/not-a-number/approve",
        &json!({}),
        &[],
    );
    assert_eq!((bad.status, bad.code().as_str()), (404, "not_found"));
}

#[test]
fn the_proposals_of_another_workspace_are_not_the_agents() {
    let (_home, daemon) = started(&["Check the migration plan first."]);
    let created = daemon.post(
        "/v1/agents?workspace=default",
        &json!({"name": "cook"}),
        &[],
    );
    assert_eq!(created.status, 201);
    let cook = daemon.get("/v1/agents/cook/memory/proposals", &[]);
    assert_eq!(cook.status, 200);
    assert_eq!(cook.json()["proposals"].as_array().unwrap().len(), 0);
    let unknown = daemon.get("/v1/agents/reviewer/memory/proposals?workspace=nobody", &[]);
    assert_eq!(unknown.status, 404);
}

#[test]
fn the_routes_want_the_token_like_every_other() {
    let (_home, daemon) = started(&["Check the migration plan first."]);
    let host = daemon.host();
    let other = format!("Bearer {}x", daemon.token);
    for (method, path) in [
        ("GET", "/v1/agents/reviewer/memory/proposals"),
        ("POST", "/v1/agents/reviewer/memory/proposals/1/approve"),
        ("POST", "/v1/agents/reviewer/memory/proposals/1/reject"),
    ] {
        for auth in [None, Some(other.as_str())] {
            let mut headers = vec![("Host", host.as_str())];
            headers.extend(auth.map(|value| ("Authorization", value)));
            let reply = daemon.send(method, path, &headers, b"");
            assert_eq!(reply.status, 401, "{method} {path} {auth:?}");
            assert_eq!(reply.code(), "unauthorized");
        }
    }
    assert_eq!(pending(&daemon).len(), 1, "nothing was decided");
}
