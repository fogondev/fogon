//! Contract tests of `MoveSource` (what the guard reads with a run's task token) against a
//! simulated Multica, contract 1.9.0. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::MoveSource;
use fogon_core::workflow::domain::AuthorKind;
use fogon_multica::{MulticaOrchestrator, Timeouts};
use support::{Reply, Server};

const TOKEN: &str = "mat_run_t0k3n";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const AGENT: &str = "22222222-2222-4222-8222-222222222222";
const MEMBER: &str = "44444444-4444-4444-8444-444444444444";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::for_run(url, TOKEN, WS_ID, Timeouts::default()).expect("valid run")
}

fn issue_json() -> String {
    format!(
        "{{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-173\",\"status\":\"in_dev\",\"project_id\":\"p1\",\
         \"creator_type\":\"agent\",\"creator_id\":\"{AGENT}\",\"created_at\":\"2026-12-08T18:44:29Z\",\
         \"parent_issue_id\":\"{ISSUE}\",\"metadata\":{{\"fogon_kind\":\"infrastructure\"}}}}"
    )
}

fn timeline(actors: bool) -> String {
    let actor = |kind: &str, id: &str| {
        if actors {
            format!(",\"actor_type\":\"{kind}\",\"actor_id\":\"{id}\"")
        } else {
            String::new()
        }
    };
    format!(
        "[{{\"id\":\"c\",\"type\":\"comment\",\"created_at\":\"2026-12-08T19:00:00Z\"}},\
         {{\"id\":\"b\",\"type\":\"activity\",\"action\":\"status_changed\",\"created_at\":\"2026-12-08T20:00:00Z\",\
          \"details\":{{\"from\":\"in_dev\",\"to\":\"blocked\"}}{}}},\
         {{\"id\":\"a\",\"type\":\"activity\",\"action\":\"status_changed\",\"created_at\":\"2026-12-08T18:50:00Z\",\
          \"details\":{{\"from\":\"todo\",\"to\":\"in_dev\"}}{}}},\
         {{\"id\":\"x\",\"type\":\"activity\",\"action\":\"assigned\",\"created_at\":\"2026-12-08T18:51:00Z\"}}]",
        actor("member", MEMBER),
        actor("system", "")
    )
}

fn multica(actors: bool, cut: bool) -> impl Fn(&support::Recorded) -> Reply {
    move |request| {
        if request.path == "/api/issues/FOGO-173" || request.path == format!("/api/issues/{ISSUE}")
        {
            return Reply::json(200, &issue_json());
        }
        if request.path == format!("/api/issues/{ISSUE}/timeline") {
            let reply = Reply::json(200, &timeline(actors));
            return if cut {
                reply.with_header("X-Timeline-Truncated", "comment,activity")
            } else {
                reply
            };
        }
        Reply::status(404)
    }
}

#[tokio::test]
async fn the_issue_is_read_by_key_with_the_run_token_and_the_fields_the_rule_needs() {
    let server = Server::start(multica(true, false));
    let issue = adapter(&server.url).move_issue("FOGO-173").await.unwrap();
    assert_eq!((issue.id.as_str(), issue.key.as_str()), (ISSUE, "FOGO-173"));
    assert_eq!(issue.project_id.as_deref(), Some("p1"));
    assert_eq!(issue.creator.kind, AuthorKind::Agent);
    assert!(issue.has_parent);
    assert_eq!(issue.kind.as_deref(), Some("infrastructure"));
    let request = &server.requests()[0];
    assert_eq!(request.path, "/api/issues/FOGO-173");
    assert_eq!(
        request.header("authorization"),
        Some("Bearer mat_run_t0k3n")
    );
    assert_eq!(request.header("x-workspace-id"), Some(WS_ID));
}

#[tokio::test]
async fn a_word_that_is_not_a_key_or_an_id_is_never_sent() {
    let server = Server::start(multica(true, false));
    for word in ["../x", "FOGO-1/comments", "a b", "", "FOGO-1?x=1"] {
        assert!(
            adapter(&server.url).move_issue(word).await.is_err(),
            "{word:?}"
        );
    }
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn the_history_has_the_status_changes_with_their_actors_oldest_first() {
    let server = Server::start(multica(true, false));
    let id = RemoteId::new(ISSUE).unwrap();
    let history = adapter(&server.url).move_history(&id).await.unwrap();
    assert!(!history.truncated);
    let moves: Vec<_> = history
        .activities
        .iter()
        .map(|a| (a.from.as_str(), a.to.as_str()))
        .collect();
    assert_eq!(moves, [("todo", "in_dev"), ("in_dev", "blocked")]);
    let ids: Vec<_> = history.activities.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["a", "b"], "the activity's own id keys a routing row");
    let system = history.activities[0].actor.as_ref().unwrap();
    assert_eq!(
        system.kind,
        AuthorKind::Other("system".into()),
        "a system change keeps its type without an actor id"
    );
    let actor = history.activities[1].actor.as_ref().unwrap();
    assert_eq!(
        (&actor.kind, actor.id.as_str()),
        (&AuthorKind::Member, MEMBER)
    );
}

#[tokio::test]
async fn a_timeline_cut_on_activities_is_reported_as_incomplete() {
    let server = Server::start(multica(true, true));
    let id = RemoteId::new(ISSUE).unwrap();
    assert!(
        adapter(&server.url)
            .move_history(&id)
            .await
            .unwrap()
            .truncated
    );
}

#[tokio::test]
async fn a_timeline_without_actors_is_an_error_with_no_fallback() {
    let server = Server::start(multica(false, false));
    let id = RemoteId::new(ISSUE).unwrap();
    assert!(adapter(&server.url).move_history(&id).await.is_err());
}

#[tokio::test]
async fn an_agent_or_a_member_without_an_actor_id_has_no_actor() {
    let body = "[{\"id\":\"a\",\"type\":\"activity\",\"action\":\"status_changed\",\
        \"created_at\":\"2026-12-08T18:50:00Z\",\"details\":{\"from\":\"todo\",\"to\":\"in_dev\"},\
        \"actor_type\":\"agent\"},\
        {\"id\":\"b\",\"type\":\"activity\",\"action\":\"status_changed\",\
        \"created_at\":\"2026-12-08T18:55:00Z\",\"details\":{\"from\":\"in_dev\",\"to\":\"done\"},\
        \"actor_type\":\"member\",\"actor_id\":\"\"}]";
    let server = Server::start(move |request: &support::Recorded| {
        if request.path == format!("/api/issues/{ISSUE}/timeline") {
            Reply::json(200, body)
        } else {
            Reply::status(404)
        }
    });
    let id = RemoteId::new(ISSUE).unwrap();
    let history = adapter(&server.url).move_history(&id).await.unwrap();
    assert_eq!(history.activities.len(), 2);
    assert!(history.activities.iter().all(|a| a.actor.is_none()));
}
