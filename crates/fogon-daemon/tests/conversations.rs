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

/// Stores a pending proposal for `conversation` straight in the state database: the agent's
/// `propose_ticket` call is the only way to make one, and a test has no agent.
fn seed_proposal(home: &Home, conversation: &str, id: &str, title: &str) {
    use fogon_core::work::domain::{ConversationId, ProposalId, ProposedTicket, TicketProposal};
    let path = home.dir.path().join(".fogon/state.db");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let store = SqliteWorkStore::open(&path).await.unwrap();
        let proposal = TicketProposal::pending(
            ProposalId::new(id),
            ConversationId::new(conversation),
            ProposedTicket::new(title, "Why.", &["it works".to_owned()]).unwrap(),
            Vec::new(),
            1_700_000_000_000,
        )
        .unwrap();
        store.add_proposal(&proposal).await.unwrap();
    });
}

#[test]
fn a_person_confirms_or_rejects_the_proposals_of_a_conversation() {
    let (home, daemon) = started();
    let (agent, project) = default_agent(&daemon);
    let id = daemon
        .post(
            "/v1/conversations",
            &json!({"agent": agent, "project": project}),
            &[],
        )
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    seed_proposal(&home, &id, "prop-1", "Add a retry");
    seed_proposal(&home, &id, "prop-2", "Drop the cache");

    let listed = daemon.get(&format!("/v1/conversations/{id}/proposals"), &[]);
    assert_eq!(listed.status, 200, "{}", listed.body);
    let all = listed.json()["proposals"].as_array().unwrap().clone();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0]["status"], "pending");
    assert_eq!(all[0]["ticket"]["title"], "Add a retry");
    assert!(all[0]["created_at"].as_str().unwrap().ends_with('Z'));

    let confirmed = daemon.post(
        &format!("/v1/conversations/{id}/proposals/prop-1/confirm"),
        &json!({}),
        &[],
    );
    assert_eq!(confirmed.status, 200, "{}", confirmed.body);
    let body = confirmed.json();
    assert_eq!(body["status"], "confirmed");
    assert_eq!(body["tickets"][0]["project"], project.as_str());
    assert!(body["decided_at"].as_str().unwrap().ends_with('Z'));

    let again = daemon.post(
        &format!("/v1/conversations/{id}/proposals/prop-1/confirm"),
        &json!({}),
        &[],
    );
    assert_eq!(again.status, 409, "{}", again.body);
    assert_eq!(again.json()["error"]["code"], "conflict");

    let rejected = daemon.post(
        &format!("/v1/conversations/{id}/proposals/prop-2/reject"),
        &json!({}),
        &[],
    );
    assert_eq!(rejected.status, 200, "{}", rejected.body);
    assert_eq!(rejected.json()["status"], "rejected");
    assert!(rejected.json()["tickets"].as_array().unwrap().is_empty());
    let missing = daemon.post(
        &format!("/v1/conversations/{id}/proposals/nope/confirm"),
        &json!({}),
        &[],
    );
    assert_eq!(missing.status, 404);
}

#[test]
fn deleting_an_agent_closes_its_conversations_and_posting_says_so() {
    let (_home, daemon) = started();
    let (_, project) = default_agent(&daemon);
    assert_eq!(
        daemon
            .post("/v1/agents", &json!({"name": "helper"}), &[])
            .status,
        201
    );
    assert_eq!(
        daemon
            .post(
                &format!("/v1/projects/{project}/agents"),
                &json!({"agent": "helper"}),
                &[],
            )
            .status,
        200
    );
    let id = daemon
        .post(
            "/v1/conversations",
            &json!({"agent": "helper", "project": project}),
            &[],
        )
        .json()["id"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        daemon
            .post(
                &format!("/v1/conversations/{id}/messages"),
                &json!({"text": "hi"}),
                &[],
            )
            .status,
        201
    );
    let gone = daemon.delete("/v1/agents/helper");
    assert_eq!(gone.status, 204, "{}", gone.body);
    let conversation = daemon.get(&format!("/v1/conversations/{id}"), &[]).json();
    assert_eq!(conversation["status"], "closed");
    assert_eq!(conversation["agent_deleted"], true);
    let refused = daemon.post(
        &format!("/v1/conversations/{id}/messages"),
        &json!({"text": "again"}),
        &[],
    );
    assert_eq!(refused.status, 409, "{}", refused.body);
    assert_eq!(refused.json()["error"]["code"], "agent_deleted");
    // The history is still readable.
    let thread = daemon
        .get(&format!("/v1/conversations/{id}/messages"), &[])
        .json();
    assert_eq!(thread["messages"].as_array().unwrap().len(), 1);
}
