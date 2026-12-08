//! `AC35g`: contract tests of `LinkedPrs` against a simulated Multica that follows
//! `.fogon/contracts/multica.yaml` 1.8.0 (`listIssuePullRequests`). Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::factory::domain::RemoteId;
use fogon_core::pass::application::{LinkedPrs, LinkedPrsError};
use fogon_multica::MulticaOrchestrator;
use support::{Reply, Server};

const WORKSPACE: &str = "fogondev";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, "a-token", WORKSPACE).expect("valid configuration")
}

fn issue() -> RemoteId {
    RemoteId::new(ISSUE).expect("valid ID")
}

#[tokio::test]
async fn it_reads_the_five_fields_and_nothing_else() {
    let server = Server::start(|_| {
        Reply::json(
            200,
            r#"{"auto_complete":{"state":"terminal"},"pull_requests":[
              {"provider":"github","repo_owner":"fogondev","repo_name":"fogon","number":114,
               "state":"merged","html_url":"https://evil.example/x","title":"TITLE-MARKER",
               "branch":"BRANCH-MARKER","checks_rollup":"success","author_login":"AUTHOR-MARKER"}]}"#,
        )
    });
    let list = adapter(&server.url).linked(&issue()).await.unwrap();
    assert_eq!(list.dropped, 0);
    assert_eq!(list.rows.len(), 1);
    let row = &list.rows[0];
    assert_eq!(
        (
            row.provider.as_str(),
            row.owner.as_str(),
            row.name.as_str(),
            row.number,
            row.state.as_str()
        ),
        ("github", "fogondev", "fogon", 114, "merged")
    );
    let shown = format!("{list:?}");
    for marker in [
        "evil.example",
        "TITLE-MARKER",
        "BRANCH-MARKER",
        "AUTHOR-MARKER",
    ] {
        assert!(!shown.contains(marker), "{marker}");
    }
    let sent = &server.requests()[0];
    assert_eq!(sent.method, "GET");
    assert_eq!(sent.path, format!("/api/issues/{ISSUE}/pull-requests"));
    assert_eq!(sent.header("x-workspace-slug"), Some(WORKSPACE));
}

#[tokio::test]
async fn a_row_that_is_not_a_github_pull_request_is_dropped_and_counted() {
    let rows = [
        r#"{"provider":"gitlab","repo_owner":"o","repo_name":"r","number":1,"state":"open"}"#,
        r#"{"provider":"github","repo_owner":"../x","repo_name":"r","number":1,"state":"open"}"#,
        r#"{"provider":"github","repo_owner":"o","repo_name":"r/s","number":1,"state":"open"}"#,
        r#"{"provider":"github","repo_owner":"o","repo_name":"r","number":0,"state":"open"}"#,
        r#"{"provider":"github","repo_owner":"o","repo_name":"r","number":9007199254740992,"state":"open"}"#,
        r#"{"provider":"github","repo_owner":"o","repo_name":"r","number":"7","state":"open"}"#,
        r#"{"provider":"github","repo_owner":"o","number":7,"state":"open"}"#,
        r#"{"provider":"github","repo_owner":"o","repo_name":"r","number":7,"state":"open"}"#,
    ];
    let body = format!(r#"{{"pull_requests":[{}]}}"#, rows.join(","));
    let server = Server::start(move |_| Reply::json(200, &body));
    let list = adapter(&server.url).linked(&issue()).await.unwrap();
    assert_eq!(list.rows.len(), 1);
    assert_eq!(list.rows[0].number, 7);
    assert_eq!(list.dropped, 7);
}

#[tokio::test]
async fn an_issue_without_pull_requests_gives_an_empty_list() {
    let server = Server::start(|_| Reply::json(200, r#"{"pull_requests":[]}"#));
    let list = adapter(&server.url).linked(&issue()).await.unwrap();
    assert_eq!(list.rows.len(), 0);
    assert_eq!(list.dropped, 0);
}

#[tokio::test]
async fn an_unknown_issue_is_not_found_and_other_failures_are_failed() {
    let server = Server::start(|_| Reply::json(404, r#"{"error":"issue not found"}"#));
    assert_eq!(
        adapter(&server.url).linked(&issue()).await,
        Err(LinkedPrsError::NotFound)
    );
    let server = Server::start(|_| Reply::status(500));
    assert_eq!(
        adapter(&server.url).linked(&issue()).await,
        Err(LinkedPrsError::Failed)
    );
    let server = Server::start(|_| Reply::json(200, "not json"));
    assert_eq!(
        adapter(&server.url).linked(&issue()).await,
        Err(LinkedPrsError::Failed)
    );
    let server = Server::start(|_| Reply::json(200, r#"{"other":[]}"#));
    assert_eq!(
        adapter(&server.url).linked(&issue()).await,
        Err(LinkedPrsError::Failed)
    );
}

#[tokio::test]
async fn an_id_that_is_not_a_uuid_is_refused_before_any_request() {
    let server = Server::start(|_| Reply::json(200, r#"{"pull_requests":[]}"#));
    let bad = RemoteId::new("../etc").unwrap();
    assert_eq!(
        adapter(&server.url).linked(&bad).await,
        Err(LinkedPrsError::Failed)
    );
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn a_body_over_1_mib_is_an_error() {
    let padding = "a".repeat(1024 * 1024 + 10);
    let body = format!(r#"{{"pull_requests":[],"pad":"{padding}"}}"#);
    let server = Server::start(move |_| Reply::json(200, &body));
    assert_eq!(
        adapter(&server.url).linked(&issue()).await,
        Err(LinkedPrsError::Failed)
    );
}
