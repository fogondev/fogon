//! Contract tests of `IssueNotes` (part CH4) against a simulated Multica: the comments of an issue
//! with their ids and parents, and a reply under a comment. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::chat::application::IssueNotes;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::domain::AuthorKind;
use fogon_multica::MulticaOrchestrator;
use serde_json::Value;
use support::{Reply, Server};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const AGENT: &str = "22222222-2222-4222-8222-222222222222";
const MEMBER: &str = "44444444-4444-4444-8444-444444444444";
const NOTE: &str = "cccccccc-cccc-4ccc-8ccc-cccccccccccc";
const REPLY: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, TOKEN, WORKSPACE).expect("valid configuration")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

fn multica(request: &support::Recorded) -> Reply {
    if request.path == "/api/workspaces" {
        return Reply::json(
            200,
            "[{\"id\":\"11111111-1111-4111-8111-111111111111\",\"slug\":\"fogondev\"}]",
        );
    }
    let comments = format!("/api/issues/{ISSUE}/comments");
    if request.method == "GET" && request.path == format!("{comments}?fold=false") {
        return Reply::json(
            200,
            &format!(
                "[{{\"id\":\"{REPLY}\",\"parent_id\":\"{NOTE}\",\"author_type\":\"member\",\
                 \"author_id\":\"{MEMBER}\",\"content\":\"yes\",\"created_at\":\"2026-12-07T07:15:00Z\"}},\
                 {{\"id\":\"{NOTE}\",\"parent_id\":null,\"author_type\":\"agent\",\
                 \"author_id\":\"{AGENT}\",\"content\":\"a note\",\"created_at\":\"2026-12-07T07:14:00Z\"}},\
                 {{\"author_type\":\"agent\",\"author_id\":\"{AGENT}\",\"content\":\"no id\",\
                 \"created_at\":\"2026-12-07T07:00:00Z\"}}]"
            ),
        );
    }
    if request.method == "POST" && request.path == comments {
        return Reply::json(
            201,
            &format!(
                "{{\"id\":\"{REPLY}\",\"parent_id\":\"{NOTE}\",\"author_type\":\"member\",\
                 \"author_id\":\"{MEMBER}\",\"content\":\"x\",\"created_at\":\"2026-12-07T07:15:00Z\"}}"
            ),
        );
    }
    Reply::status(404)
}

#[tokio::test]
async fn the_comments_come_oldest_first_with_their_ids_and_parents() {
    let server = Server::start(multica);
    let comments = adapter(&server.url)
        .thread_comments(&id(ISSUE))
        .await
        .unwrap();
    // The comment without an id cannot be a note and is left out.
    let ids: Vec<_> = comments.iter().map(|c| c.id.as_str().to_owned()).collect();
    assert_eq!(ids, [NOTE, REPLY]);
    assert_eq!(comments[0].parent, None);
    assert_eq!(comments[1].parent, Some(id(NOTE)));
    assert_eq!(comments[0].author.kind, AuthorKind::Agent);
    assert_eq!(comments[0].author.id, id(AGENT));
    assert_eq!(comments[1].author.kind, AuthorKind::Member);
    assert_eq!(comments[0].at, 1_796_627_640_000);
}

#[tokio::test]
async fn a_reply_is_posted_under_its_parent_and_returns_the_stored_comment() {
    let server = Server::start(multica);
    let posted = adapter(&server.url)
        .reply(&id(ISSUE), &id(NOTE), "thanks")
        .await
        .unwrap();
    assert_eq!(posted.id, id(REPLY));
    assert_eq!(posted.at, 1_796_627_700_000);
    let sent: Vec<_> = server
        .requests()
        .into_iter()
        .filter(|r| r.method == "POST")
        .collect();
    assert_eq!(sent.len(), 1);
    let body: Value = serde_json::from_str(&sent[0].body).unwrap();
    assert_eq!(
        body,
        serde_json::json!({"content": "thanks", "parent_id": NOTE})
    );
}

#[tokio::test]
async fn an_empty_or_huge_reply_is_refused_before_any_call() {
    let server = Server::start(multica);
    let notes = adapter(&server.url);
    for text in [String::new(), "x".repeat(64 * 1024 + 1)] {
        let refused = notes.reply(&id(ISSUE), &id(NOTE), &text).await;
        assert!(matches!(
            refused,
            Err(OrchestratorError::UnexpectedResponse(_))
        ));
    }
    assert!(server.requests().iter().all(|r| r.method != "POST"));
}
