//! Contract tests of the Multica adapter against a simulated Multica
//! (`.fogon/contracts/multica.yaml`). Never a real Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::time::Duration;

use fogon_core::factory::application::{Orchestrator, OrchestratorError};
use fogon_multica::{MulticaOrchestrator, Timeouts};
use support::{Body, Reply, Server, dead_url};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";

fn adapter(url: &str) -> MulticaOrchestrator {
    MulticaOrchestrator::new(url, TOKEN, WORKSPACE).expect("valid configuration")
}

fn fast(url: &str) -> MulticaOrchestrator {
    let timeouts = Timeouts {
        connect: Duration::from_millis(300),
        request: Duration::from_millis(300),
    };
    MulticaOrchestrator::with_timeouts(url, TOKEN, WORKSPACE, timeouts).expect("valid")
}

#[test]
fn the_destination_is_the_host_and_only_an_explicit_port() {
    for (url, expected) in [
        ("https://multica.example.com", "multica.example.com"),
        (
            "https://multica.example.com/some/path/",
            "multica.example.com",
        ),
        (
            "https://multica.example.com:8443/x",
            "multica.example.com:8443",
        ),
        ("http://127.0.0.1:3000", "127.0.0.1:3000"),
        ("http://localhost", "localhost"),
    ] {
        assert_eq!(adapter(url).destination(), expected, "{url}");
    }
}

/// Every error the adapter returns must be free of the token (AC10).
fn assert_clean(error: &OrchestratorError) {
    assert!(!error.to_string().contains(TOKEN), "leaked: {error}");
    assert!(!format!("{error:?}").contains(TOKEN), "leaked: {error:?}");
}

async fn failure(url: &str, adapter: &MulticaOrchestrator) -> OrchestratorError {
    let error = adapter.version().await.expect_err("must fail");
    assert_clean(&error);
    assert!(
        !error.to_string().contains("nope"),
        "a response body was echoed: {error} ({url})"
    );
    error
}

fn server_with(workspaces: Reply, config: Reply) -> Server {
    let workspaces = std::sync::Mutex::new(Some(workspaces));
    let config = std::sync::Mutex::new(Some(config));
    // Each reply is served once; the tests call `version()` once.
    Server::start(move |request| match request.path.as_str() {
        "/api/workspaces" => workspaces
            .lock()
            .unwrap()
            .take()
            .unwrap_or(Reply::status(500)),
        "/api/config" => config.lock().unwrap().take().unwrap_or(Reply::status(500)),
        _ => Reply::status(404),
    })
}

const OK_WORKSPACES: &str = "[{\"slug\":\"fogondev\"}]";

#[tokio::test]
async fn reports_the_server_version() {
    let server = Server::healthy(WORKSPACE, "{\"server_version\":\"0.11.1\",\"other\":1}");
    assert_eq!(adapter(&server.url).version().await, Ok("0.11.1".into()));
}

#[tokio::test]
async fn strips_one_leading_v_and_reports_unknown_when_missing() {
    let server = Server::healthy(WORKSPACE, "{\"server_version\":\"v0.11.1\"}");
    assert_eq!(adapter(&server.url).version().await, Ok("0.11.1".into()));

    for config in [
        "{}",
        "{\"server_version\":\"\"}",
        "{\"server_version\":\"v\"}",
    ] {
        let server = Server::healthy(WORKSPACE, config);
        assert_eq!(adapter(&server.url).version().await, Ok("unknown".into()));
    }
}

#[tokio::test]
async fn an_unprintable_version_is_reported_as_unknown() {
    for hostile in [
        "\\u001b[2J\\u001b]0;pwned\\u0007",
        "0.1\\nok   fake: line",
        "has space",
        "0.1.0-é",
        &"9".repeat(65),
    ] {
        let config: &'static str =
            Box::leak(format!("{{\"server_version\":\"{hostile}\"}}").into_boxed_str());
        let server = Server::healthy(WORKSPACE, config);
        assert_eq!(adapter(&server.url).version().await, Ok("unknown".into()));
    }
}

#[tokio::test]
async fn a_path_prefix_is_kept() {
    let server = Server::start(|request| match request.path.as_str() {
        "/multica/api/workspaces" => Reply::json(200, OK_WORKSPACES),
        "/multica/api/config" => Reply::json(200, "{\"server_version\":\"1.2.3\"}"),
        _ => Reply::status(404),
    });
    let url = format!("{}/multica/", server.url);
    assert_eq!(adapter(&url).version().await, Ok("1.2.3".into()));
}

#[tokio::test]
async fn sends_the_token_only_to_the_workspaces_endpoint() {
    let server = Server::healthy(WORKSPACE, "{}");
    adapter(&server.url).version().await.expect("healthy");

    let requests = server.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].method, "GET");
    assert_eq!(requests[0].path, "/api/workspaces");
    assert_eq!(
        requests[0].header("authorization"),
        Some(format!("Bearer {TOKEN}").as_str())
    );
    assert_eq!(requests[0].header("x-workspace-slug"), Some(WORKSPACE));
    assert_eq!(requests[1].path, "/api/config");
    assert_eq!(requests[1].header("authorization"), None);
}

#[tokio::test]
async fn rejected_credentials_are_unauthorized() {
    for status in [401, 403] {
        let server = server_with(Reply::status(status), Reply::json(200, "{}"));
        let error = failure(&server.url, &adapter(&server.url)).await;
        assert_eq!(error, OrchestratorError::Unauthorized);
        // The config endpoint is not even asked.
        assert_eq!(server.requests().len(), 1);
    }
}

#[tokio::test]
async fn a_workspace_the_account_is_not_a_member_of_is_not_found() {
    let server = server_with(
        Reply::json(200, "[{\"slug\":\"other\"}]"),
        Reply::json(200, "{}"),
    );
    let error = failure(&server.url, &adapter(&server.url)).await;
    assert_eq!(
        error,
        OrchestratorError::WorkspaceNotFound(WORKSPACE.into())
    );

    // Exact match: a slug that only contains the workspace does not count.
    let server = server_with(
        Reply::json(200, "[{\"slug\":\"fogondev2\"},{\"slug\":\"Fogondev\"}]"),
        Reply::json(200, "{}"),
    );
    let error = failure(&server.url, &adapter(&server.url)).await;
    assert_eq!(
        error,
        OrchestratorError::WorkspaceNotFound(WORKSPACE.into())
    );
}

#[tokio::test]
async fn nothing_listening_is_unreachable_quickly() {
    let url = dead_url();
    let started = std::time::Instant::now();
    let error = failure(&url, &fast(&url)).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    let OrchestratorError::Unreachable(reason) = error else {
        panic!("expected Unreachable, got {error:?}");
    };
    assert!(reason.contains("connection refused"), "{reason}");
    assert!(reason.contains(&url), "{reason}");
}

#[tokio::test]
async fn a_silent_server_times_out() {
    let server = server_with(
        Reply::json(200, OK_WORKSPACES).delayed(Duration::from_secs(3)),
        Reply::json(200, "{}"),
    );
    let started = std::time::Instant::now();
    let error = failure(&server.url, &fast(&server.url)).await;
    assert!(started.elapsed() < Duration::from_secs(2));
    let OrchestratorError::Unreachable(reason) = error else {
        panic!("expected Unreachable, got {error:?}");
    };
    assert!(reason.contains("timed out after 300ms"), "{reason}");
}

#[tokio::test]
async fn unexpected_statuses_name_the_method_path_and_status() {
    for status in [500, 502, 302, 404, 204] {
        let server = server_with(Reply::status(status), Reply::json(200, "{}"));
        let error = failure(&server.url, &adapter(&server.url)).await;
        assert_eq!(
            error,
            OrchestratorError::UnexpectedResponse(format!(
                "GET /api/workspaces returned HTTP {status}"
            )),
            "status {status}"
        );
    }
    let server = server_with(Reply::json(200, OK_WORKSPACES), Reply::status(502));
    let error = failure(&server.url, &adapter(&server.url)).await;
    assert_eq!(
        error,
        OrchestratorError::UnexpectedResponse("GET /api/config returned HTTP 502".into())
    );
}

#[tokio::test]
async fn redirects_are_not_followed() {
    let other = Server::healthy(WORKSPACE, "{}");
    let target = format!("{}/api/workspaces", other.url);
    let mut redirect = Reply::status(302);
    redirect.headers.push(("Location".into(), target));
    let server = server_with(redirect, Reply::json(200, "{}"));

    let error = failure(&server.url, &adapter(&server.url)).await;
    assert_eq!(
        error,
        OrchestratorError::UnexpectedResponse("GET /api/workspaces returned HTTP 302".into())
    );
    assert!(other.requests().is_empty(), "the redirect was followed");
}

#[tokio::test]
async fn bodies_that_are_not_the_contract_json_are_unexpected() {
    for body in [
        "<html>nope</html>",
        "{\"slug\":\"fogondev\"}",
        "[{\"id\":1}]",
        "",
    ] {
        let server = server_with(Reply::json(200, body), Reply::json(200, "{}"));
        let error = failure(&server.url, &adapter(&server.url)).await;
        let OrchestratorError::UnexpectedResponse(reason) = &error else {
            panic!("expected UnexpectedResponse, got {error:?}");
        };
        assert!(reason.contains("GET /api/workspaces"), "{reason}");
        assert!(reason.contains("200"), "{reason}");
        assert!(!reason.contains("html"), "{reason}");
    }
    let server = server_with(
        Reply::json(200, OK_WORKSPACES),
        Reply::json(200, "not json nope"),
    );
    let error = failure(&server.url, &adapter(&server.url)).await;
    assert!(matches!(error, OrchestratorError::UnexpectedResponse(_)));
}

#[tokio::test]
async fn a_body_over_one_mebibyte_is_rejected_with_or_without_content_length() {
    const MIB: usize = 1024 * 1024;
    let filler = format!(
        "[{{\"slug\":\"fogondev\",\"pad\":\"{}\"}}]",
        "x".repeat(MIB)
    );
    let full = Reply::json(200, &filler);
    let chunked = Reply {
        status: 200,
        headers: Vec::new(),
        body: Body::Chunked(
            std::iter::once(b"[{\"slug\":\"fogondev\",\"pad\":\"".to_vec())
                .chain((0..24).map(|_| vec![b'x'; 64 * 1024]))
                .chain(std::iter::once(b"\"}]".to_vec()))
                .collect(),
        ),
        delay: Duration::ZERO,
    };
    for reply in [full, chunked] {
        let server = server_with(reply, Reply::json(200, "{}"));
        let error = failure(&server.url, &adapter(&server.url)).await;
        let OrchestratorError::UnexpectedResponse(reason) = &error else {
            panic!("expected UnexpectedResponse, got {error:?}");
        };
        assert!(reason.contains("GET /api/workspaces"), "{reason}");
        assert!(reason.contains("1 MiB"), "{reason}");
    }
}

#[test]
fn debug_output_never_contains_the_token() {
    let debug = format!("{:?}", adapter("https://multica.example.com"));
    assert!(!debug.contains(TOKEN), "{debug}");
    assert!(debug.contains("***"), "{debug}");
}
