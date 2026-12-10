//! Contract tests of `IssueThreads` against a simulated Multica, as an agent run's task token
//! sees it. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::workflow::application::IssueThreads;
use fogon_core::workflow::domain::AuthorKind;
use fogon_multica::{MulticaOrchestrator, Timeouts};
use support::{Reply, Server};

const TOKEN: &str = "mat_run_t0k3n";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const AGENT: &str = "22222222-2222-4222-8222-222222222222";
const RUN: &str = "33333333-3333-4333-8333-333333333333";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const MEMBER: &str = "44444444-4444-4444-8444-444444444444";
/// A chat turn: Multica lists it with an empty `issue_id`.
const CHAT: &str = "66666666-6666-4666-8666-666666666666";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::for_run(url, TOKEN, WS_ID, Timeouts::default()).expect("valid run")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

fn issue_json() -> String {
    format!(
        "{{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-116\",\"status\":\"in_dev\",\"creator_type\":\"member\",\
         \"creator_id\":\"{MEMBER}\",\"title\":\"t\",\"description\":\"d\"}}"
    )
}

fn multica(request: &support::Recorded) -> Reply {
    let tasks = format!("/api/agents/{AGENT}/tasks?limit=20");
    let issue = format!("/api/issues/{ISSUE}");
    let comments = format!("/api/issues/{ISSUE}/comments?fold=false");
    if request.path == tasks {
        return Reply::json(
            200,
            &format!(
                "[{{\"id\":\"99999999-9999-4999-8999-999999999999\",\"issue_id\":null}},\
                 {{\"id\":\"{CHAT}\",\"issue_id\":\"\",\"status\":\"running\"}},\
                 {{\"id\":\"{RUN}\",\"issue_id\":\"{ISSUE}\",\"status\":\"running\"}}]"
            ),
        );
    }
    if request.path == issue {
        return Reply::json(200, &issue_json());
    }
    if request.path == comments {
        return Reply::json(
            200,
            &format!(
                "[{{\"author_type\":\"agent\",\"author_id\":\"{AGENT}\",\"content\":\"second\",\
                 \"created_at\":\"2026-12-07T07:14:00Z\",\"attachments\":[],\
                 \"updated_at\":\"2026-12-07T07:20:00Z\",\"revision\":2}},\
                 {{\"author_type\":\"member\",\"author_id\":\"{MEMBER}\",\"content\":\"first\",\
                 \"created_at\":\"2026-12-07T06:00:00Z\",\"attachments\":[{{\"id\":\"f\"}}]}}]"
            ),
        );
    }
    if request.path == format!("/api/agents/{AGENT}") {
        return Reply::json(
            200,
            "{\"id\":\"x\",\"instructions\":\"---\\nid: ciso\\nname: CISO\\n---\\n# CISO\"}",
        );
    }
    Reply::status(404)
}

#[tokio::test]
async fn the_run_issue_is_found_with_the_run_token_and_workspace_id() {
    let server = Server::start(multica);
    let issue = adapter(&server.url)
        .run_issue(&id(AGENT), &id(RUN))
        .await
        .unwrap();
    assert_eq!((issue.id.as_str(), issue.key.as_str()), (ISSUE, "FOGO-116"));
    assert_eq!(issue.status, "in_dev");
    for request in server.requests() {
        assert_eq!(
            request.header("authorization"),
            Some("Bearer mat_run_t0k3n")
        );
        assert_eq!(request.header("x-workspace-id"), Some(WS_ID));
        assert_eq!(request.header("x-workspace-slug"), None);
        assert_eq!(request.method, "GET");
    }
}

#[tokio::test]
async fn a_run_the_agent_does_not_have_is_not_found() {
    let server = Server::start(multica);
    let other = id("55555555-5555-4555-8555-555555555555");
    let result = adapter(&server.url).run_issue(&id(AGENT), &other).await;
    assert!(
        matches!(result, Err(OrchestratorError::NotFound)),
        "{result:?}"
    );
}

/// A chat turn has no issue: Multica sends `issue_id: ""`, which is not a broken reply.
#[tokio::test]
async fn a_chat_run_has_no_issue() {
    let server = Server::start(multica);
    let result = adapter(&server.url).run_issue(&id(AGENT), &id(CHAT)).await;
    assert!(
        matches!(result, Err(OrchestratorError::NotFound)),
        "{result:?}"
    );
    assert!(
        server
            .requests()
            .iter()
            .all(|r| !r.path.starts_with("/api/issues/")),
        "no issue is read for a chat run"
    );
}

#[tokio::test]
async fn the_thread_has_its_authors_oldest_first() {
    let server = Server::start(multica);
    let thread = adapter(&server.url).thread(&id(ISSUE)).await.unwrap();
    assert_eq!(thread.issue.key, "FOGO-116");
    assert_eq!(thread.creator.kind, AuthorKind::Member);
    let bodies: Vec<&str> = thread.comments.iter().map(|c| c.body.as_str()).collect();
    assert_eq!(bodies, ["first", "second"]);
    assert_eq!(thread.comments[0].attachments, 1);
    assert_eq!(thread.comments[1].author.kind, AuthorKind::Agent);
    assert_eq!(thread.comments[1].author.id.as_str(), AGENT);
    assert_eq!(
        thread.comments[0].at,
        Timestamp(fogon_core::shared::domain::parse_rfc3339("2026-12-07T06:00:00Z").unwrap())
    );
    assert!(!thread.truncated);
    // Contract 1.10.0: the edit time and the revision, when the server gives them.
    assert_eq!(
        (thread.comments[0].updated_at, thread.comments[0].revision),
        (None, None)
    );
    assert_eq!(
        thread.comments[1].updated_at,
        Some(Timestamp(
            fogon_core::shared::domain::parse_rfc3339("2026-12-07T07:20:00Z").unwrap()
        ))
    );
    assert_eq!(thread.comments[1].revision, Some(2));
}

#[tokio::test]
async fn a_cut_comment_list_is_reported() {
    let server = Server::start(|request| {
        if request.path.contains("/comments") {
            return Reply::json(200, "[]").with_header("X-Comments-Truncated", "true");
        }
        multica(request)
    });
    let thread = adapter(&server.url).thread(&id(ISSUE)).await.unwrap();
    assert!(thread.truncated);
}

#[tokio::test]
async fn the_agent_role_comes_from_its_role_pack() {
    let server = Server::start(multica);
    let role = adapter(&server.url).agent_role(&id(AGENT)).await.unwrap();
    assert_eq!(role.as_deref(), Some("ciso"));
}

#[tokio::test]
async fn a_refused_token_is_unauthorized() {
    let server = Server::start(|_| Reply::status(401));
    let result = adapter(&server.url).thread(&id(ISSUE)).await;
    assert!(
        matches!(result, Err(OrchestratorError::Unauthorized)),
        "{result:?}"
    );
}

#[tokio::test]
async fn a_page_cursor_means_the_list_is_cut() {
    let server = Server::start(|request| {
        if request.path.contains("/comments") {
            return Reply::json(200, "[]")
                .with_header("X-Multica-Next-Before", "2026-12-07T06:00:00Z")
                .with_header("X-Multica-Next-Before-Id", ISSUE);
        }
        multica(request)
    });
    let thread = adapter(&server.url).thread(&id(ISSUE)).await.unwrap();
    assert!(thread.truncated);
    let asked: Vec<String> = server
        .requests()
        .into_iter()
        .filter(|r| r.path.contains("/comments"))
        .map(|r| r.path)
        .collect();
    assert_eq!(asked, [format!("/api/issues/{ISSUE}/comments?fold=false")]);
}
