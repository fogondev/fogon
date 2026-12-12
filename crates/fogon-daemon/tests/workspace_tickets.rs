//! The workspace tickets the desktop reads (S5, T7.1): `GET|POST /v1/workspace-tickets` over a local
//! orchestrator. A workspace without a ticket prefix takes none; one with it lists its inbox.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::assert_is_empty
)] // test code may panic

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::{Daemon, Home};
use fogon_core::work::application::WorkStore;
use fogon_core::work::domain::{KeyPrefix, WorkspaceName};
use fogon_sqlite::SqliteWorkStore;
use serde_json::json;

fn started(prefix: Option<&str>) -> (Home, Daemon) {
    let home = Home::new();
    fs::write(home.factory(), common::FACTORY).unwrap();
    fs::create_dir_all(home.dir.path().join(".fogon")).unwrap();
    if let Some(prefix) = prefix {
        let path = home.dir.path().join(".fogon/state.db");
        tokio::runtime::Runtime::new().unwrap().block_on(async {
            let store = SqliteWorkStore::open(&path).await.unwrap();
            store
                .put_workspace(&fogon_core::work::domain::Workspace::new(
                    WorkspaceName::default(),
                    1,
                ))
                .await
                .unwrap();
            store
                .set_workspace_key_prefix(
                    &WorkspaceName::default(),
                    Some(&KeyPrefix::new(prefix).unwrap()),
                )
                .await
                .unwrap();
        });
    }
    let daemon = home.start(&[]);
    let deadline = Instant::now() + Duration::from_secs(20);
    while daemon.get("/v1/workspace-tickets", &[]).status != 200 {
        assert!(Instant::now() < deadline, "the daemon never served it");
        std::thread::sleep(Duration::from_millis(50));
    }
    (home, daemon)
}

#[test]
fn a_workspace_ticket_is_created_and_listed_with_its_own_key() {
    let (_home, daemon) = started(Some("ACME"));
    let made = daemon.post(
        "/v1/workspace-tickets",
        &json!({"title": "Plan the launch", "description": "macro"}),
        &[],
    );
    assert_eq!(made.status, 201, "{}", made.body);
    let ticket = made.json();
    assert_eq!(ticket["key"], "ACME-1");
    assert_eq!(ticket["status"], "backlog");
    assert_eq!(ticket["workspace"], "default");
    assert_eq!(ticket["children"].as_array().unwrap().len(), 0);
    assert!(ticket["created_at"].as_str().unwrap().ends_with('Z'));
    let listed = daemon.get("/v1/workspace-tickets", &[]).json();
    assert_eq!(listed["tickets"].as_array().unwrap().len(), 1);
    assert_eq!(listed["tickets"][0]["title"], "Plan the launch");
    let none = daemon.get("/v1/workspace-tickets?status=done", &[]).json();
    assert!(none["tickets"].as_array().unwrap().is_empty());
}

#[test]
fn a_workspace_without_a_prefix_takes_no_ticket_and_a_bad_body_is_refused() {
    let (_home, daemon) = started(None);
    let refused = daemon.post("/v1/workspace-tickets", &json!({"title": "t"}), &[]);
    assert_eq!(refused.status, 409, "{}", refused.body);
    let bad = daemon.post("/v1/workspace-tickets", &json!({"title": " "}), &[]);
    assert_eq!(bad.status, 400, "{}", bad.body);
    let unknown = daemon.post(
        "/v1/workspace-tickets",
        &json!({"title": "t", "status": "todo"}),
        &[],
    );
    assert_eq!(
        unknown.status, 400,
        "a workspace ticket takes no state: {}",
        unknown.body
    );
    assert_eq!(
        daemon.get("/v1/workspace-tickets?status=nope", &[]).status,
        400
    );
    assert_eq!(daemon.get("/v1/workspace-tickets?limit=0", &[]).status, 400);
}
