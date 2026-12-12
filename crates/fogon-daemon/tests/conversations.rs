//! The conversations the desktop manages (S9, D145): `GET|POST /v1/conversations`, `GET
//! /v1/conversations/{id}`, `GET|POST /v1/conversations/{id}/messages` and `POST
//! /v1/conversations/{id}/close`, over a local orchestrator that holds a second workspace. Posting
//! never creates a ticket: the ticket chat of a project keeps working beside them.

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
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project, Workspace, WorkspaceName};
use fogon_sqlite::SqliteWorkStore;
use serde_json::{Value, json};

/// A home whose state already holds the workspace `acme` with the project `store` in it.
fn home_with_acme() -> Home {
    let home = Home::new();
    fs::write(home.factory(), common::FACTORY).unwrap();
    fs::create_dir_all(home.dir.path().join(".fogon")).unwrap();
    let path = home.dir.path().join(".fogon/state.db");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let store = SqliteWorkStore::open(&path).await.unwrap();
        let acme = WorkspaceName::new("acme").unwrap();
        store
            .put_workspace(&Workspace::new(acme.clone(), 1))
            .await
            .unwrap();
        let project = Project::new(
            "store",
            KeyPrefix::new("STORE").unwrap(),
            AgentProfile::new("claude-code"),
        )
        .in_workspace(acme);
        store.put_project(&project).await.unwrap();
    });
    home
}

/// Waits for the daemon to serve its engine and have synced the factory's project.
fn ready(daemon: &Daemon) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let projects = daemon.get("/v1/projects", &[]);
        let synced = projects.status == 200
            && projects.json()["projects"]
                .as_array()
                .is_some_and(|all| all.iter().any(|p| p["synced"] == true));
        if synced && daemon.get("/v1/conversations", &[]).status == 200 {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "the conversations were never served"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn started() -> (Home, Daemon) {
    let home = home_with_acme();
    let daemon = home.start(&[]);
    ready(&daemon);
    (home, daemon)
}

/// The default agent of the factory's first project, and the project.
fn default_agent(daemon: &Daemon) -> (String, String) {
    let agents = daemon.get("/v1/agents", &[]).json();
    for agent in agents["agents"].as_array().unwrap() {
        if let Some(project) = agent["default_for"].as_array().and_then(|p| p.first()) {
            return (
                agent["name"].as_str().unwrap().to_owned(),
                project.as_str().unwrap().to_owned(),
            );
        }
    }
    panic!("no default agent in {agents}");
}

#[test]
fn a_conversation_is_opened_posted_to_read_and_closed_with_no_ticket() {
    let (_home, daemon) = started();
    let (agent, project) = default_agent(&daemon);
    let opened = daemon.post(
        "/v1/conversations",
        &json!({"agent": agent, "project": project, "title": "Pricing"}),
        &[],
    );
    assert_eq!(opened.status, 201, "{}", opened.body);
    let conversation = opened.json();
    assert_eq!(conversation["workspace"], "default");
    assert_eq!(conversation["agent"], agent.as_str());
    assert_eq!(conversation["project"], project.as_str());
    assert_eq!(conversation["title"], "Pricing");
    assert_eq!(conversation["status"], "open");
    assert_eq!(conversation["spent_tokens"], 0);
    assert_eq!(conversation["budget_tokens"], 200_000);
    assert!(conversation["created_at"].as_str().unwrap().ends_with('Z'));
    let id = conversation["id"].as_str().unwrap().to_owned();

    for text in ["one", "two", "three"] {
        let posted = daemon.post(
            &format!("/v1/conversations/{id}/messages"),
            &json!({"text": text}),
            &[],
        );
        assert_eq!(posted.status, 201, "{}", posted.body);
        assert_eq!(posted.json()["author"], "human");
    }
    let page = daemon
        .get(
            &format!("/v1/conversations/{id}/messages?after=1&limit=1"),
            &[],
        )
        .json();
    assert_eq!(page["messages"].as_array().unwrap().len(), 1);
    assert_eq!(page["messages"][0]["seq"], 2);
    assert_eq!(page["messages"][0]["text"], "two");

    let one = daemon.get(&format!("/v1/conversations/{id}"), &[]);
    assert_eq!(one.status, 200, "{}", one.body);
    let listed = daemon
        .get(
            &format!("/v1/conversations?agent={agent}&project={project}"),
            &[],
        )
        .json();
    assert_eq!(listed["conversations"].as_array().unwrap().len(), 1);
    let none = daemon.get("/v1/conversations?project=nowhere", &[]).json();
    assert!(none["conversations"].as_array().unwrap().is_empty());

    // The thread of a conversation is not the chat of a ticket: no chat exists.
    let chats = daemon.get(&format!("/v1/chat/{project}"), &[]).json();
    assert!(
        chats["chats"].as_array().unwrap().is_empty(),
        "no ticket was created: {chats}"
    );

    let closed = daemon.post(&format!("/v1/conversations/{id}/close"), &json!({}), &[]);
    assert_eq!(closed.status, 200, "{}", closed.body);
    assert_eq!(closed.json()["status"], "closed");
    let late = daemon.post(
        &format!("/v1/conversations/{id}/messages"),
        &json!({"text": "late"}),
        &[],
    );
    assert_eq!((late.status, late.code().as_str()), (409, "conflict"));
}

#[test]
fn a_bad_request_says_why() {
    let (_home, daemon) = started();
    let (agent, project) = default_agent(&daemon);
    let id = daemon
        .post("/v1/conversations", &json!({"agent": agent}), &[])
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    let blank = daemon.post(
        &format!("/v1/conversations/{id}/messages"),
        &json!({"text": "  "}),
        &[],
    );
    assert_eq!((blank.status, blank.code().as_str()), (400, "invalid_body"));
    let name = daemon.post("/v1/conversations", &json!({"agent": "Not Valid"}), &[]);
    assert_eq!((name.status, name.code().as_str()), (400, "invalid_name"));
    let ghost = daemon.post("/v1/conversations", &json!({"agent": "ghost"}), &[]);
    assert_eq!((ghost.status, ghost.code().as_str()), (404, "not_found"));
    let body = daemon.post(
        "/v1/conversations",
        &json!({"agent": agent, "extra": 1}),
        &[],
    );
    assert_eq!((body.status, body.code().as_str()), (400, "invalid_body"));
    let limit = daemon.get("/v1/conversations?limit=0", &[]);
    assert_eq!(
        (limit.status, limit.code().as_str()),
        (400, "invalid_query")
    );
    let workspace = daemon.get("/v1/conversations?workspace=Not%20Valid", &[]);
    assert_eq!(workspace.status, 400);
    let missing = daemon.get("/v1/conversations/nope", &[]);
    assert_eq!(
        (missing.status, missing.code().as_str()),
        (404, "not_found")
    );
    // An agent that is not assigned to the project.
    assert_eq!(
        daemon
            .post("/v1/agents", &json!({"name": "outsider"}), &[])
            .status,
        201
    );
    let unassigned = daemon.post(
        "/v1/conversations",
        &json!({"agent": "outsider", "project": project}),
        &[],
    );
    assert_eq!(
        (unassigned.status, unassigned.code().as_str()),
        (409, "conflict")
    );
}

#[test]
fn a_workspace_sees_only_its_own_conversations() {
    let (_home, daemon) = started();
    let (agent, _) = default_agent(&daemon);
    let mine = daemon
        .post("/v1/conversations", &json!({"agent": agent}), &[])
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        daemon
            .post("/v1/agents?workspace=acme", &json!({"name": "ops"}), &[])
            .status,
        201
    );
    let theirs = daemon.post(
        "/v1/conversations?workspace=acme",
        &json!({"agent": "ops"}),
        &[],
    );
    assert_eq!(theirs.status, 201, "{}", theirs.body);
    assert_eq!(theirs.json()["workspace"], "acme");

    let acme: Value = daemon.get("/v1/conversations?workspace=acme", &[]).json();
    assert_eq!(acme["conversations"].as_array().unwrap().len(), 1);
    assert_eq!(acme["conversations"][0]["agent"], "ops");
    let default: Value = daemon.get("/v1/conversations", &[]).json();
    assert_eq!(default["conversations"].as_array().unwrap().len(), 1);
    assert_eq!(default["conversations"][0]["id"], mine.as_str());

    // The conversation of default is a 404 from acme, on every route.
    for reply in [
        daemon.get(&format!("/v1/conversations/{mine}?workspace=acme"), &[]),
        daemon.get(
            &format!("/v1/conversations/{mine}/messages?workspace=acme"),
            &[],
        ),
        daemon.post(
            &format!("/v1/conversations/{mine}/messages?workspace=acme"),
            &json!({"text": "hi"}),
            &[],
        ),
        daemon.post(
            &format!("/v1/conversations/{mine}/close?workspace=acme"),
            &json!({}),
            &[],
        ),
    ] {
        assert_eq!(reply.status, 404, "{}", reply.body);
    }
    // An agent of default cannot talk in acme.
    let cross = daemon.post(
        "/v1/conversations?workspace=acme",
        &json!({"agent": agent}),
        &[],
    );
    assert_eq!(cross.status, 404, "{}", cross.body);
}
