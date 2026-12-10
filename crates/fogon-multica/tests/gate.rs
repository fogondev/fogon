//! Contract tests of `GateIssues` (contract 1.5.0) against a simulated Multica, as the CI gate's
//! run token sees it. Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::GateIssues;
use fogon_core::workflow::domain::ci_gate::RejectsMetadata;
use fogon_multica::{MulticaOrchestrator, Timeouts};
use support::{Reply, Server};

const TOKEN: &str = "distinctive-gate-run-value";
const WS_ID: &str = "11111111-1111-4111-8111-111111111111";
const ISSUE: &str = "aaaaaaaa-aaaa-4aaa-8aaa-aaaaaaaaaaaa";
const AGENT: &str = "22222222-2222-4222-8222-222222222222";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::for_run(url, TOKEN, WS_ID, Timeouts::default()).expect("valid run")
}

fn id(value: &str) -> RemoteId {
    RemoteId::new(value).expect("valid ID")
}

fn issue_with(metadata: &str) -> String {
    format!(
        "{{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-1\",\"status\":\"integration\",\"creator_type\":\"member\",\
         \"creator_id\":\"{AGENT}\",\"project_id\":\"p-1\",\"metadata\":{metadata}}}"
    )
}

/// Multica answers `{"issues": [...]}` (contract 1.10.2); a bare array is still read.
#[tokio::test]
async fn the_children_are_read_from_the_servers_wrapper() {
    let body = format!(
        "{{\"issues\":[{{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-2\",\"status\":\"infra\",\
         \"metadata\":{{\"fogon_kind\":\"infrastructure\"}}}}]}}"
    );
    let server = Server::start(move |_| Reply::json(200, &body));
    let children = adapter(&server.url).children(&id(ISSUE)).await.unwrap();
    let seen: Vec<_> = children
        .iter()
        .map(|c| (c.key.as_str(), c.status.as_str(), c.kind.as_deref()))
        .collect();
    assert_eq!(seen, [("FOGO-2", "infra", Some("infrastructure"))]);
}

#[tokio::test]
async fn the_children_are_read_with_their_status_and_kind() {
    let body = format!(
        "[{{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-2\",\"status\":\"infra\",\"metadata\":{{\"fogon_kind\":\"infrastructure\"}}}},\
         {{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-3\",\"status\":\"done\",\"metadata\":null}},\
         {{\"id\":\"{ISSUE}\",\"identifier\":\"FOGO-4\",\"status\":\"todo\",\"metadata\":{{\"fogon_kind\":7}}}}]"
    );
    let server = Server::start(move |_| Reply::json(200, &body));
    let children = adapter(&server.url).children(&id(ISSUE)).await.unwrap();
    let seen: Vec<_> = children
        .iter()
        .map(|c| (c.key.as_str(), c.status.as_str(), c.kind.as_deref()))
        .collect();
    assert_eq!(
        seen,
        [
            ("FOGO-2", "infra", Some("infrastructure")),
            ("FOGO-3", "done", None),
            ("FOGO-4", "todo", None),
        ]
    );
    let request = &server.requests()[0];
    assert_eq!(
        (request.method.as_str(), request.path.as_str()),
        ("GET", format!("/api/issues/{ISSUE}/children").as_str())
    );
    assert_eq!(request.header("x-workspace-id"), Some(WS_ID));
}

#[tokio::test]
async fn the_issue_is_read_with_its_project_and_rejection_count() {
    for (metadata, expected) in [
        ("null", RejectsMetadata::Missing),
        ("{}", RejectsMetadata::Missing),
        (
            "{\"fogon_rejects_integration\":2}",
            RejectsMetadata::Number(2),
        ),
        (
            "{\"fogon_rejects_integration\":\"1\"}",
            RejectsMetadata::Text("1".into()),
        ),
        ("{\"fogon_rejects_integration\":-1}", RejectsMetadata::Other),
        (
            "{\"fogon_rejects_integration\":1.5}",
            RejectsMetadata::Other,
        ),
        (
            "{\"fogon_rejects_integration\":{\"a\":1}}",
            RejectsMetadata::Other,
        ),
        ("[1]", RejectsMetadata::Other),
    ] {
        let body = issue_with(metadata);
        let server = Server::start(move |_| Reply::json(200, &body));
        let issue = adapter(&server.url).issue(&id(ISSUE)).await.unwrap();
        assert_eq!(issue.rejects, expected, "{metadata}");
        assert_eq!(issue.project_id.as_deref(), Some("p-1"));
        assert_eq!(
            (issue.key.as_str(), issue.status.as_str()),
            ("FOGO-1", "integration")
        );
        let request = &server.requests()[0];
        assert_eq!(
            (request.method.as_str(), request.path.as_str()),
            ("GET", format!("/api/issues/{ISSUE}").as_str())
        );
        assert_eq!(request.header("x-workspace-id"), Some(WS_ID));
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {TOKEN}").as_str())
        );
    }
}

#[tokio::test]
async fn the_writes_send_exactly_the_requests_of_the_contract() {
    let server = Server::start(|_| Reply::json(200, "{}"));
    let multica = adapter(&server.url);
    multica
        .post_comment(&id(ISSUE), "```yaml\nfogon: verdict\n```")
        .await
        .unwrap();
    multica
        .set_status(&id(ISSUE), "security_review")
        .await
        .unwrap();
    multica
        .set_metadata(&id(ISSUE), "fogon_rejects_integration", "2")
        .await
        .unwrap();
    multica
        .set_metadata(&id(ISSUE), "fogon_resume_status", "in_dev")
        .await
        .unwrap();
    multica.assign_agent(&id(ISSUE), &id(AGENT)).await.unwrap();
    let seen: Vec<(String, String, String)> = server
        .requests()
        .into_iter()
        .map(|r| (r.method, r.path, r.body))
        .collect();
    let issue = format!("/api/issues/{ISSUE}");
    let expected = [
        (
            "POST",
            format!("{issue}/comments"),
            r#"{"content":"```yaml\nfogon: verdict\n```"}"#.to_owned(),
        ),
        (
            "PUT",
            issue.clone(),
            r#"{"status":"security_review"}"#.to_owned(),
        ),
        (
            "PUT",
            format!("{issue}/metadata/fogon_rejects_integration"),
            r#"{"value":"2"}"#.to_owned(),
        ),
        (
            "PUT",
            format!("{issue}/metadata/fogon_resume_status"),
            r#"{"value":"in_dev"}"#.to_owned(),
        ),
        (
            "PUT",
            issue,
            format!(r#"{{"assignee_id":"{AGENT}","assignee_type":"agent"}}"#),
        ),
    ];
    for (got, want) in seen.iter().zip(expected) {
        assert_eq!((got.0.as_str(), &got.1, &got.2), (want.0, &want.1, &want.2));
    }
    assert_eq!(seen.len(), 5);
}

#[tokio::test]
async fn other_metadata_keys_and_bad_values_are_refused_before_sending() {
    let server = Server::start(|_| Reply::json(200, "{}"));
    let multica = adapter(&server.url);
    for key in ["fogon_kind", "fogon_rejects_qa", "../x", ""] {
        assert!(
            multica.set_metadata(&id(ISSUE), key, "1").await.is_err(),
            "{key}"
        );
    }
    let long = "x".repeat(257);
    assert!(
        multica
            .set_metadata(&id(ISSUE), "fogon_resume_status", &long)
            .await
            .is_err()
    );
    assert!(multica.post_comment(&id(ISSUE), "").await.is_err());
    assert!(
        multica
            .post_comment(&id(ISSUE), &"x".repeat(64 * 1024 + 1))
            .await
            .is_err()
    );
    assert!(
        multica
            .set_status(&id("not-a-uuid"), "in_dev")
            .await
            .is_err()
    );
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn a_refused_write_is_an_error_without_the_body() {
    let server = Server::start(|_| Reply::json(422, "{\"error\":\"secret detail\"}"));
    let error = adapter(&server.url)
        .set_status(&id(ISSUE), "nowhere")
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        OrchestratorError::Rejected { status: 422, .. }
    ));
    assert!(!error.to_string().contains("secret detail"));
    assert!(!format!("{error:?}").contains(TOKEN));
}

#[tokio::test]
async fn routing_writes_are_checked_again_by_the_adapter() {
    use fogon_core::workflow::application::RoutingWrites;
    let server = Server::start(|_| Reply::json(200, "{}"));
    let multica = adapter(&server.url);
    for key in [
        "fogon_rejects_design_review",
        "fogon_rejects_security_review",
        "fogon_rejects_qa_review",
    ] {
        multica
            .route_metadata(&id(ISSUE), key, "1000")
            .await
            .unwrap();
    }
    multica.route_status(&id(ISSUE), "in_dev").await.unwrap();
    let sent = server.requests().len();
    assert_eq!(sent, 4);
    for status in ["done", "cancelled", "backlog", "todo", "In Dev", ""] {
        assert!(
            multica.route_status(&id(ISSUE), status).await.is_err(),
            "{status}"
        );
    }
    for (key, value) in [
        ("fogon_rejects_integration", "1001"),
        ("fogon_rejects_integration", "-1"),
        ("fogon_rejects_integration", "1e2"),
        ("fogon_rejects_integration", ""),
        ("fogon_resume_status", "In Dev"),
        ("fogon_rejects_qa", "1"),
    ] {
        assert!(
            multica
                .route_metadata(&id(ISSUE), key, value)
                .await
                .is_err(),
            "{key}={value}"
        );
    }
    assert_eq!(server.requests().len(), sent, "nothing was sent");
}

#[tokio::test]
async fn ac29_a_note_outside_the_allow_list_is_refused_before_any_request() {
    use fogon_core::workflow::application::RoutingWrites;
    use fogon_core::workflow::domain::routing::note_text;
    let server = Server::start(|_| Reply::json(201, "{}"));
    let multica = adapter(&server.url);
    let good = note_text(
        "run-1",
        "rejection limit reached on FOGO-1 at security_review",
    );
    multica.route_note(&id(ISSUE), &good).await.unwrap();
    assert_eq!(server.requests().len(), 1);
    for bad in [
        "free text".to_owned(),
        good.replace("fogond (router)", "someone"),
        good.replace("[chief-of-staff]", "[developer]"),
        format!("{good} <script>"),
        note_text("run-1", &"a".repeat(5000)),
    ] {
        assert!(multica.route_note(&id(ISSUE), &bad).await.is_err());
    }
    assert_eq!(server.requests().len(), 1, "nothing else was sent");
}

#[tokio::test]
async fn the_chief_of_staff_is_assigned_with_the_agent_type_and_the_resume_status_is_written() {
    use fogon_core::workflow::application::RoutingWrites;
    let server = Server::start(|_| Reply::json(200, "{}"));
    let multica = adapter(&server.url);
    multica.route_assign(&id(ISSUE), &id(AGENT)).await.unwrap();
    multica
        .route_metadata(&id(ISSUE), "fogon_resume_status", "in_dev")
        .await
        .unwrap();
    let requests = server.requests();
    assert!(requests[0].body.contains("\"assignee_type\":\"agent\""));
    assert!(requests[0].body.contains(AGENT));
    assert!(requests[1].path.ends_with("/metadata/fogon_resume_status"));
}

#[tokio::test]
async fn the_human_is_read_from_the_token_user() {
    let server = Server::start(|_| Reply::json(200, "{\"id\":\"user-1\",\"name\":\"x\"}"));
    let me = adapter(&server.url).current_user().await.unwrap();
    assert_eq!(me.as_str(), "user-1");
    assert_eq!(server.requests()[0].path, "/api/me");
}

#[tokio::test]
async fn the_humans_merge_moves_an_issue_to_done_with_one_put_and_a_gate_never_can() {
    use fogon_core::pass::application::IssueDone;
    let server = Server::start(|_| Reply::json(200, "{}"));
    let multica = adapter(&server.url);
    assert!(multica.set_status(&id(ISSUE), "done").await.is_err());
    assert!(server.requests().is_empty());
    multica.mark_done(&id(ISSUE)).await.unwrap();
    let seen = server.requests();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].method, "PUT");
    assert_eq!(seen[0].path, format!("/api/issues/{ISSUE}"));
    assert_eq!(seen[0].body, r#"{"status":"done"}"#);
    assert!(multica.mark_done(&id("not-a-uuid")).await.is_err());
    assert_eq!(server.requests().len(), 1);
}
