//! The API through the router, in process: scopes, protocol, limits, the claim, the ordered
//! events, the leases and the user routes.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, StatusCode};
use common::{build, event, within, world, world_with};
use fogon_core::work::domain::WorkspaceName;
use serde_json::json;

// ---- tokens and scopes

#[tokio::test]
async fn a_call_without_a_good_token_is_unauthorized() {
    let w = world().await;
    for token in [None, Some("fgu_nope"), Some("")] {
        let reply = w
            .send(build(Method::GET, "/v1/projects", token, None, None))
            .await;
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{token:?}");
        assert_eq!(reply.code(), "unauthorized");
        assert_eq!(reply.headers["www-authenticate"], "Bearer");
    }
}

#[tokio::test]
async fn a_runtime_token_cannot_reach_the_user_or_admin_routes() {
    let w = world().await;
    let (runtime, _) = w.register("mac").await;
    for (method, uri) in [
        (Method::GET, "/v1/projects"),
        (Method::GET, "/v1/runtimes"),
        (Method::GET, "/v1/stats"),
        (Method::GET, "/v1/events"),
        (Method::GET, "/v1/tickets/FOGO-1"),
        (Method::GET, "/v1/runs/id-1/events"),
    ] {
        let reply = w.call(method, uri, &runtime, None).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::FORBIDDEN, "forbidden"),
            "{uri}"
        );
    }
    let reply = w
        .call(
            Method::POST,
            "/v1/tokens",
            &runtime,
            Some(json!({"label": "x"})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_user_token_cannot_reach_the_runtime_or_admin_routes() {
    let w = world().await;
    let reply = w
        .call(
            Method::POST,
            "/v1/runtime/claim",
            &w.user,
            Some(json!({"free_slots": 1})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.user,
            Some(json!({"label": "x"})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = w.call(Method::GET, "/v1/projects", &w.user, None).await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = w.call(Method::GET, "/v1/projects", &w.admin, None).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "an admin may do what a user does"
    );
}

#[tokio::test]
async fn a_revoked_token_is_refused_at_once() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.admin,
            Some(json!({"label": "cli"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let (id, secret) = (
        made.body["id"].as_str().unwrap().to_owned(),
        made.body["token"].as_str().unwrap().to_owned(),
    );
    assert_eq!(
        w.call(Method::GET, "/v1/projects", &secret, None)
            .await
            .status,
        StatusCode::OK
    );
    let revoked = w
        .call(Method::DELETE, &format!("/v1/tokens/{id}"), &w.admin, None)
        .await;
    assert_eq!(revoked.status, StatusCode::NO_CONTENT);
    assert_eq!(
        w.call(Method::GET, "/v1/projects", &secret, None)
            .await
            .status,
        StatusCode::UNAUTHORIZED
    );
    let again = w
        .call(Method::DELETE, &format!("/v1/tokens/{id}"), &w.admin, None)
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn tokens_are_stored_hashed_and_shown_once() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.admin,
            Some(json!({"label": "cli"})),
        )
        .await;
    let secret = made.body["token"].as_str().unwrap().to_owned();
    assert!(secret.starts_with("fgu_"));
    for stored in w.auth_store.tokens() {
        assert_ne!(stored.hash, secret);
        assert!(!format!("{stored:?}").contains(&secret));
    }
    // Nothing the API lists carries a secret.
    let (runtime, _) = w.register("mac").await;
    let listed = w.call(Method::GET, "/v1/runtimes", &w.user, None).await;
    let text = listed.body.to_string();
    assert!(!text.contains(&runtime) && !text.contains(&secret));
}

#[tokio::test]
async fn a_registration_token_registers_once_and_expires() {
    let w = world().await;
    let registration = w.registration_token().await;
    let body = json!({"name": "mac", "providers": ["claude-code"], "capacity": 1});
    let first = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            &registration,
            Some(body.clone()),
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED);
    let second = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            &registration,
            Some(body.clone()),
        )
        .await;
    assert_eq!(
        (second.status, second.code()),
        (StatusCode::UNAUTHORIZED, "unauthorized")
    );
    let short = w
        .call(
            Method::POST,
            "/v1/runtimes/tokens",
            &w.admin,
            Some(json!({"label": "short", "ttl_seconds": 1})),
        )
        .await
        .body["token"]
        .as_str()
        .unwrap()
        .to_owned();
    w.clock.advance(1_000);
    let late = w
        .call(Method::POST, "/v1/runtimes/register", &short, Some(body))
        .await;
    assert_eq!(late.status, StatusCode::UNAUTHORIZED);
    let too_long = w
        .call(
            Method::POST,
            "/v1/runtimes/tokens",
            &w.admin,
            Some(json!({"label": "x", "ttl_seconds": 10_000_000})),
        )
        .await;
    assert_eq!(too_long.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn a_user_token_cannot_register_a_runtime_and_a_taken_name_conflicts() {
    let w = world().await;
    let body = json!({"name": "mac", "providers": ["claude-code"], "capacity": 1});
    let reply = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            &w.user,
            Some(body.clone()),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    w.register("mac").await;
    let registration = w.registration_token().await;
    let taken = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            &registration,
            Some(body),
        )
        .await;
    assert_eq!(
        (taken.status, taken.code()),
        (StatusCode::CONFLICT, "conflict")
    );
    let bad = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            &registration,
            Some(json!({"name": "x y", "providers": ["claude-code"], "capacity": 1})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

// ---- protocol, limits, shapes

#[tokio::test]
async fn the_runtime_routes_need_the_protocol_header_and_the_others_refuse_a_wrong_one() {
    let w = world().await;
    let (runtime, _) = w.register("mac").await;
    let body = json!({"free_slots": 1});
    for protocol in [None, Some("2"), Some("one")] {
        let reply = w
            .send(build(
                Method::POST,
                "/v1/runtime/claim",
                Some(&runtime),
                protocol,
                Some(&body),
            ))
            .await;
        assert_eq!(reply.status, StatusCode::UPGRADE_REQUIRED, "{protocol:?}");
        assert_eq!(reply.code(), "protocol_unsupported");
        assert_eq!(reply.body["error"]["supported"], json!([1]));
    }
    let without = w
        .send(build(
            Method::GET,
            "/v1/projects",
            Some(&w.user),
            None,
            None,
        ))
        .await;
    assert_eq!(without.status, StatusCode::OK);
    let wrong = w
        .send(build(
            Method::GET,
            "/v1/projects",
            Some(&w.user),
            Some("2"),
            None,
        ))
        .await;
    assert_eq!(wrong.status, StatusCode::UPGRADE_REQUIRED);
    assert_eq!(without.headers["fogon-protocol"], "1");
    assert_eq!(without.headers["cache-control"], "no-store");
}

#[tokio::test]
async fn health_and_version_need_no_token() {
    let w = world().await;
    let health = w
        .send(build(Method::GET, "/v1/health", None, None, None))
        .await;
    assert_eq!(
        (health.status, health.body["status"].as_str()),
        (StatusCode::OK, Some("ok"))
    );
    let version = w
        .send(build(Method::GET, "/v1/version", None, None, None))
        .await;
    assert_eq!(
        version.body["version"],
        fogon_orchestrator_http::CONTRACT_VERSION
    );
    assert_eq!(
        (
            version.body["protocol_min"].as_i64(),
            version.body["protocol_max"].as_i64()
        ),
        (Some(1), Some(1))
    );
    let unknown = w
        .send(build(Method::GET, "/v1/nothing", None, None, None))
        .await;
    assert_eq!(
        (unknown.status, unknown.code()),
        (StatusCode::NOT_FOUND, "not_found")
    );
    let method = w
        .send(build(Method::PUT, "/v1/health", None, None, None))
        .await;
    assert_eq!(method.status, StatusCode::METHOD_NOT_ALLOWED);
}

#[tokio::test]
async fn bodies_are_capped_typed_and_parsed() {
    let w = world().await;
    let big = "x".repeat(16 * 1024 + 1);
    let reply = w
        .call(
            Method::POST,
            "/v1/projects/fogon/messages",
            &w.user,
            Some(json!({"text": big})),
        )
        .await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::PAYLOAD_TOO_LARGE, "payload_too_large")
    );
    let fits = "x".repeat(16 * 1024 - 64);
    let reply = w
        .call(
            Method::POST,
            "/v1/projects/fogon/messages",
            &w.user,
            Some(json!({"text": fits})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let huge = "x".repeat(1024 * 1024 + 10);
    let (runtime, _) = w.register("mac").await;
    let reply = w
        .call(
            Method::POST,
            "/v1/runs/id-1/events",
            &runtime,
            Some(json!({"events": [{"seq": 1, "at": 1, "kind": "text", "payload": huge}]})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    let mut plain = build(
        Method::POST,
        "/v1/projects/fogon/messages",
        Some(&w.user),
        None,
        None,
    );
    *plain.body_mut() = Body::from("{\"text\":\"hi\"}");
    plain
        .headers_mut()
        .insert("content-type", "text/plain".parse().unwrap());
    assert_eq!(
        w.send(plain).await.status,
        StatusCode::UNSUPPORTED_MEDIA_TYPE
    );
    let mut broken = build(
        Method::POST,
        "/v1/projects/fogon/messages",
        Some(&w.user),
        None,
        None,
    );
    *broken.body_mut() = Body::from("{not json");
    broken
        .headers_mut()
        .insert("content-type", "application/json".parse().unwrap());
    let reply = w.send(broken).await;
    assert_eq!(
        (reply.status, reply.code()),
        (StatusCode::BAD_REQUEST, "invalid_request")
    );
}

// ---- the claim

#[tokio::test]
async fn a_runtime_of_another_workspace_cannot_claim_a_run_of_default() {
    let w = world().await;
    let other = w.workspace("other").await;
    let (outsider, _) = w.register_with(&other, "outsider").await;
    w.post_first_message("hello").await;
    assert_eq!(
        w.claim(&outsider).await.status,
        StatusCode::NO_CONTENT,
        "the run of a project of default is not for a runtime of other"
    );
    let (insider, _) = w.register("insider").await;
    let got = w.claim(&insider).await;
    assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
    assert_eq!(got.body["run"]["status"], "claimed");
}

#[tokio::test]
async fn tokens_are_created_in_the_workspace_of_the_caller() {
    let w = world().await;
    let other = w.workspace("other").await;
    let created = w
        .call(
            Method::POST,
            "/v1/tokens",
            &other,
            Some(json!({"label": "app"})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let principal = w
        .auth
        .authenticate(created.body["token"].as_str().expect("token"))
        .await
        .expect("auth");
    assert_eq!(
        principal.workspace().map(WorkspaceName::as_str),
        Some("other")
    );
    // The default admin keeps creating tokens in default, as before.
    let plain = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.admin,
            Some(json!({"label": "app"})),
        )
        .await;
    let principal = w
        .auth
        .authenticate(plain.body["token"].as_str().expect("token"))
        .await
        .expect("auth");
    assert_eq!(
        principal.workspace().map(WorkspaceName::as_str),
        Some("default")
    );
    // An administrator of another workspace cannot revoke a token of default.
    let all = w.auth_store.tokens();
    let default_user = all
        .iter()
        .find(|t| {
            t.label == "app" && t.workspace.as_ref().map(WorkspaceName::as_str) == Some("default")
        })
        .expect("a token of default");
    let refused = w
        .call(
            Method::DELETE,
            &format!("/v1/tokens/{}", default_user.id),
            &other,
            None,
        )
        .await;
    assert_eq!(refused.status, StatusCode::NOT_FOUND, "{:?}", refused.body);
}

#[tokio::test]
async fn a_claim_with_no_work_is_204_and_with_work_is_200() {
    let w = world_with(100).await;
    let (runtime, _) = w.register("mac").await;
    let started = std::time::Instant::now();
    let empty = w.claim(&runtime).await;
    assert_eq!(empty.status, StatusCode::NO_CONTENT);
    assert!(started.elapsed() >= Duration::from_millis(80), "it waited");
    let key = w.post_first_message("hello").await;
    let got = w.claim(&runtime).await;
    assert_eq!(got.status, StatusCode::OK, "{:?}", got.body);
    assert_eq!(got.body["ticket"]["key"], key.as_str());
    assert_eq!(got.body["run"]["status"], "claimed");
    assert_eq!(got.body["messages"][0]["text"], "hello");
    assert_eq!(got.body["lease"]["runtime"], "mac");
    let none_free = w
        .call(
            Method::POST,
            "/v1/runtime/claim",
            &runtime,
            Some(json!({"free_slots": 0})),
        )
        .await;
    assert_eq!(none_free.status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_long_poll_wakes_when_a_run_is_queued() {
    let w = world_with(10_000).await;
    let (runtime, _) = w.register("mac").await;
    let waiting = {
        let router = w.router.clone();
        let runtime = runtime.clone();
        tokio::spawn(async move {
            let request = build(
                Method::POST,
                "/v1/runtime/claim",
                Some(&runtime),
                Some("1"),
                Some(&json!({"free_slots": 1})),
            );
            tower::ServiceExt::oneshot(router, request)
                .await
                .expect("response")
                .status()
        })
    };
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!waiting.is_finished(), "the claim waits for work");
    w.post_first_message("wake up").await;
    let status = within(3_000, waiting).await.expect("task");
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn a_runtime_only_gets_what_it_can_run() {
    let w = world().await;
    let mut project = fogon_core::work::application::wire::ProjectDto::from(
        &w.plane.projects().await.unwrap()[0],
    );
    project.profile.runtime = Some("other".to_owned());
    let applied = w
        .call(
            Method::PUT,
            "/v1/projects/fogon",
            &w.user,
            Some(serde_json::to_value(&project).unwrap()),
        )
        .await;
    assert_eq!(applied.status, StatusCode::OK);
    let (runtime, _) = w.register("mac").await;
    w.post_first_message("for another runtime").await;
    assert_eq!(w.claim(&runtime).await.status, StatusCode::NO_CONTENT);
}

// ---- a run, its events and its lease

async fn started_run(w: &common::World) -> (String, String, String) {
    let (runtime, _) = w.register("mac").await;
    let key = w.post_first_message("hello").await;
    let task = w.claim(&runtime).await;
    let run = task.body["run"]["id"].as_str().unwrap().to_owned();
    let started = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/start"),
            &runtime,
            None,
        )
        .await;
    assert_eq!(
        (started.status, started.body["status"].as_str()),
        (StatusCode::OK, Some("running"))
    );
    (runtime, run, key)
}

#[tokio::test]
async fn events_are_acked_in_order_and_a_gap_says_what_it_expects() {
    let w = world().await;
    let (runtime, run, _) = started_run(&w).await;
    let uri = format!("/v1/runs/{run}/events");
    let first = w
        .call(
            Method::POST,
            &uri,
            &runtime,
            Some(json!({"events": [event(1, "a"), event(2, "b")]})),
        )
        .await;
    assert_eq!(
        (
            first.status,
            first.body["acked_seq"].as_u64(),
            first.body["cancel"].as_bool()
        ),
        (StatusCode::OK, Some(2), Some(false))
    );
    let again = w
        .call(
            Method::POST,
            &uri,
            &runtime,
            Some(json!({"events": [event(1, "a"), event(2, "b"), event(3, "c")]})),
        )
        .await;
    assert_eq!(again.body["acked_seq"], 3, "what is stored is ignored");
    let gap = w
        .call(
            Method::POST,
            &uri,
            &runtime,
            Some(json!({"events": [event(5, "e")]})),
        )
        .await;
    assert_eq!((gap.status, gap.code()), (StatusCode::CONFLICT, "seq_gap"));
    assert_eq!(gap.body["error"]["expected_seq"], 4);
    let stored = w
        .call(
            Method::GET,
            &format!("/v1/runs/{run}/events?after=1"),
            &w.user,
            None,
        )
        .await;
    let seqs: Vec<u64> = stored.body["events"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["seq"].as_u64().unwrap())
        .collect();
    assert_eq!(seqs, [2, 3]);
    let bad_kind = w
        .call(
            Method::POST,
            &uri,
            &runtime,
            Some(json!({"events": [{"seq": 4, "at": 1, "kind": "nope", "payload": ""}]})),
        )
        .await;
    assert_eq!(bad_kind.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn an_expired_lease_is_lease_lost_on_every_run_call() {
    let w = world().await;
    let (runtime, run, _) = started_run(&w).await;
    w.clock.advance(60_001);
    for (uri, body) in [
        (
            format!("/v1/runs/{run}/events"),
            Some(json!({"events": [event(1, "a")]})),
        ),
        (format!("/v1/runs/{run}/start"), None),
        (
            format!("/v1/runs/{run}/complete"),
            Some(json!({"status": "succeeded"})),
        ),
        (
            format!("/v1/runs/{run}/tools/get_ticket"),
            Some(json!({"arguments": {}})),
        ),
    ] {
        let reply = w.call(Method::POST, &uri, &runtime, body).await;
        assert_eq!(
            (reply.status, reply.code()),
            (StatusCode::CONFLICT, "lease_lost"),
            "{uri}"
        );
    }
    let beat = w
        .call(Method::POST, "/v1/runtime/heartbeat", &runtime, None)
        .await;
    assert_eq!(beat.body["lost"], json!([run]));
}

#[tokio::test]
async fn a_runtime_cannot_touch_the_run_of_another() {
    let w = world().await;
    let (_, run, _) = started_run(&w).await;
    let (other, _) = w.register("other").await;
    for (uri, body) in [
        (
            format!("/v1/runs/{run}/events"),
            Some(json!({"events": [event(1, "a")]})),
        ),
        (
            format!("/v1/runs/{run}/complete"),
            Some(json!({"status": "succeeded"})),
        ),
        (
            format!("/v1/runs/{run}/tools/get_ticket"),
            Some(json!({"arguments": {}})),
        ),
        (format!("/v1/runs/{run}/start"), None),
    ] {
        let reply = w.call(Method::POST, &uri, &other, body).await;
        assert_eq!(reply.code(), "lease_lost", "{uri}");
    }
    let beat = w
        .call(Method::POST, "/v1/runtime/heartbeat", &other, None)
        .await;
    assert_eq!(beat.body["renewed"], json!([]));
}

#[tokio::test]
async fn a_heartbeat_renews_and_a_cancel_reaches_the_runtime() {
    let w = world().await;
    let (runtime, run, key) = started_run(&w).await;
    let beat = w
        .call(Method::POST, "/v1/runtime/heartbeat", &runtime, None)
        .await;
    assert_eq!(beat.body["renewed"], json!([run.clone()]));
    assert_eq!(beat.body["cancel"], json!([]));
    let cancelled = w
        .call(
            Method::POST,
            &format!("/v1/tickets/{key}/cancel"),
            &w.user,
            None,
        )
        .await;
    assert_eq!(cancelled.body["status"], "cancelled");
    let beat = w
        .call(Method::POST, "/v1/runtime/heartbeat", &runtime, None)
        .await;
    assert_eq!(beat.body["cancel"], json!([run.clone()]));
    let acked = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/events"),
            &runtime,
            Some(json!({"events": [event(1, "a")]})),
        )
        .await;
    assert_eq!(acked.body["cancel"], true);
}

#[tokio::test]
async fn completing_a_run_moves_the_ticket() {
    let w = world().await;
    let (runtime, run, key) = started_run(&w).await;
    let done = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/complete"),
            &runtime,
            Some(json!({
                "status": "succeeded", "session": "sess-1",
                "usage": {"input_tokens": 10, "output_tokens": 5},
                "delivered": "done", "result": {"summary": "all good", "pull_requests": ["pr/1"]}
            })),
        )
        .await;
    assert_eq!(
        (done.status, done.body["status"].as_str()),
        (StatusCode::OK, Some("succeeded"))
    );
    let ticket = w
        .call(Method::GET, &format!("/v1/tickets/{key}"), &w.user, None)
        .await;
    assert_eq!(ticket.body["status"], "done");
    assert_eq!(ticket.body["result"]["summary"], "all good");
    let stats = w.call(Method::GET, "/v1/stats", &w.user, None).await;
    assert_eq!(stats.body["projects"][0]["usage"]["input_tokens"], 10);
    assert_eq!(stats.body["projects"][0]["by_status"]["succeeded"], 1);
    let bad = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/complete"),
            &runtime,
            Some(json!({"status": "running"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn deregistering_returns_the_claimed_runs_and_ends_the_token() {
    let w = world().await;
    let (runtime, _) = w.register("mac").await;
    w.post_first_message("hello").await;
    let task = w.claim(&runtime).await;
    let run = task.body["run"]["id"].as_str().unwrap().to_owned();
    let gone = w.call(Method::DELETE, "/v1/runtime", &runtime, None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(w.claim(&runtime).await.status, StatusCode::UNAUTHORIZED);
    let runtimes = w.call(Method::GET, "/v1/runtimes", &w.user, None).await;
    assert_eq!(runtimes.body["runtimes"], json!([]));
    let (second, _) = w.register("second").await;
    let again = w.claim(&second).await;
    assert_eq!(again.body["run"]["id"], run.as_str());
    assert_eq!(again.body["run"]["attempt"], 2);
}

#[tokio::test]
async fn an_inflight_claim_never_hands_a_run_to_a_deregistered_or_revoked_runtime() {
    for revoke_token in [false, true] {
        let w = world_with(10_000).await;
        let (runtime, _) = w.register("mac").await;
        let waiting = {
            let router = w.router.clone();
            let runtime = runtime.clone();
            tokio::spawn(async move {
                let request = build(
                    Method::POST,
                    "/v1/runtime/claim",
                    Some(&runtime),
                    Some("1"),
                    Some(&json!({"free_slots": 1})),
                );
                tower::ServiceExt::oneshot(router, request)
                    .await
                    .expect("response")
                    .status()
            })
        };
        tokio::time::sleep(Duration::from_millis(100)).await;
        if revoke_token {
            let hash = fogon_core::work::application::TokenCrypto::hash(
                &fogon_orchestrator_http::Sha256Tokens,
                &runtime,
            );
            let record = fogon_core::work::application::AuthStore::token_by_hash(
                w.auth_store.as_ref(),
                &hash,
            )
            .await
            .unwrap()
            .expect("record");
            w.auth.revoke(&record.id).await.expect("revoke");
        } else {
            let gone = w.call(Method::DELETE, "/v1/runtime", &runtime, None).await;
            assert_eq!(gone.status, StatusCode::NO_CONTENT);
        }
        let key = w.post_first_message("wake up").await;
        let status = within(3_000, waiting).await.expect("task");
        assert_eq!(
            status,
            StatusCode::UNAUTHORIZED,
            "revoke_token={revoke_token}"
        );
        let runs = w
            .call(
                Method::GET,
                &format!("/v1/tickets/{key}/runs"),
                &w.user,
                None,
            )
            .await;
        assert_eq!(
            runs.body["runs"][0]["status"], "queued",
            "the run was never leased to the gone runtime"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_registration_token_is_not_spent_when_the_name_is_taken_concurrently() {
    let w = world().await;
    let mut tokens = Vec::new();
    for _ in 0..6 {
        tokens.push(w.registration_token().await);
    }
    let attempts: Vec<_> = tokens
        .iter()
        .map(|token| {
            let router = w.router.clone();
            let token = token.clone();
            tokio::spawn(async move {
                let request = build(
                    Method::POST,
                    "/v1/runtimes/register",
                    Some(&token),
                    Some("1"),
                    Some(&json!({"name": "mac", "providers": ["claude-code"], "capacity": 1})),
                );
                tower::ServiceExt::oneshot(router, request)
                    .await
                    .expect("response")
                    .status()
            })
        })
        .collect();
    let mut won = 0;
    let mut losers = Vec::new();
    for (token, attempt) in tokens.iter().zip(attempts) {
        match attempt.await.expect("task") {
            StatusCode::CREATED => won += 1,
            StatusCode::CONFLICT => losers.push(token.clone()),
            other => panic!("unexpected {other}"),
        }
    }
    assert_eq!(won, 1, "exactly one registration takes the name");
    for (n, token) in losers.iter().enumerate() {
        let reply = w
            .call(
                Method::POST,
                "/v1/runtimes/register",
                token,
                Some(json!({"name": format!("other-{n}"), "providers": ["claude-code"], "capacity": 1})),
            )
            .await;
        assert_eq!(
            reply.status,
            StatusCode::CREATED,
            "a token that lost the name is still good: {:?}",
            reply.body
        );
    }
}

#[tokio::test]
async fn register_authenticates_before_it_reads_the_body() {
    let w = world().await;
    let big = "x".repeat(2 * 1024 * 1024);
    let reply = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            "fgr_nope",
            Some(json!({"name": big})),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn bad_query_values_get_the_stable_json_error() {
    let w = world().await;
    for uri in [
        "/v1/tickets/FOGO-1/messages?after=abc",
        "/v1/projects/fogon/tickets?limit=many",
        "/v1/runs/id-1/events?after=-1",
    ] {
        let reply = w.call(Method::GET, uri, &w.user, None).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(reply.code(), "invalid_request", "{uri}");
        assert!(
            reply.headers["content-type"]
                .to_str()
                .unwrap()
                .starts_with("application/json"),
            "{uri}"
        );
        assert!(
            !reply.body["error"]["message"]
                .as_str()
                .unwrap_or("")
                .contains("u64"),
            "no serde internals: {uri}"
        );
    }
}

#[tokio::test]
async fn bad_path_values_get_the_stable_json_error() {
    let w = world().await;
    for (method, uri) in [
        (Method::GET, "/v1/tickets/%FF/messages"),
        (Method::GET, "/v1/runs/%FF/events"),
        (Method::DELETE, "/v1/runtimes/%FF"),
    ] {
        let reply = w.call(method, uri, &w.admin, None).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{uri}");
        assert_eq!(reply.code(), "invalid_request", "{uri}");
        assert!(
            reply.headers["content-type"]
                .to_str()
                .unwrap()
                .starts_with("application/json"),
            "{uri}"
        );
    }
}

#[tokio::test]
async fn an_admin_can_revoke_a_runtime_and_its_token() {
    let w = world().await;
    let (runtime, id) = w.register("mac").await;
    let key = w.post_first_message("hello").await;
    let task = w.claim(&runtime).await;
    assert_eq!(task.status, StatusCode::OK);
    let uri = format!("/v1/runtimes/{id}");
    let denied = w.call(Method::DELETE, &uri, &w.user, None).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let own = w.call(Method::DELETE, &uri, &runtime, None).await;
    assert_eq!(own.status, StatusCode::FORBIDDEN);
    let gone = w.call(Method::DELETE, &uri, &w.admin, None).await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    assert_eq!(w.claim(&runtime).await.status, StatusCode::UNAUTHORIZED);
    let listed = w.call(Method::GET, "/v1/runtimes", &w.user, None).await;
    assert_eq!(listed.body["runtimes"], json!([]));
    let runs = w
        .call(
            Method::GET,
            &format!("/v1/tickets/{key}/runs"),
            &w.user,
            None,
        )
        .await;
    assert_eq!(
        runs.body["runs"][0]["status"], "queued",
        "its run went back"
    );
    let again = w.call(Method::DELETE, &uri, &w.admin, None).await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

// ---- tools

struct Recording(std::sync::Mutex<Vec<(String, String, String)>>);

#[async_trait::async_trait]
impl fogon_core::work::application::ToolHost for Recording {
    async fn call(
        &self,
        run: &fogon_core::work::domain::Run,
        call: &fogon_core::work::runtime::ToolCall,
    ) -> fogon_core::work::runtime::ToolReply {
        self.0.lock().unwrap().push((
            run.id.to_string(),
            call.tool.clone(),
            call.arguments.clone(),
        ));
        fogon_core::work::runtime::ToolReply {
            content: "{\"ok\":true}".to_owned(),
            is_error: false,
        }
    }
}

#[tokio::test]
async fn a_tool_call_reaches_the_host_only_for_a_run_the_runtime_holds() {
    let mut w = world().await;
    let host = std::sync::Arc::new(Recording(std::sync::Mutex::default()));
    w.router = w.api.clone().with_tools(host.clone()).router();
    let (runtime, run, _) = started_run(&w).await;
    let reply = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/tools/deliver_result"),
            &runtime,
            Some(json!({"arguments": {"outcome": "done"}})),
        )
        .await;
    assert_eq!(
        (reply.status, reply.body["is_error"].as_bool()),
        (StatusCode::OK, Some(false))
    );
    assert_eq!(reply.body["content"], "{\"ok\":true}");
    let seen = host.0.lock().unwrap().clone();
    assert_eq!(
        seen,
        [(
            run.clone(),
            "deliver_result".to_owned(),
            "{\"outcome\":\"done\"}".to_owned()
        )]
    );
    let (other, _) = w.register("other").await;
    let refused = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/tools/deliver_result"),
            &other,
            Some(json!({"arguments": {}})),
        )
        .await;
    assert_eq!(refused.code(), "lease_lost");
    assert_eq!(host.0.lock().unwrap().len(), 1, "the host never heard it");
    let bad_name = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/tools/Bad-Name"),
            &runtime,
            Some(json!({"arguments": {}})),
        )
        .await;
    assert_eq!(bad_name.status, StatusCode::BAD_REQUEST);
    let no_args = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/tools/get_ticket"),
            &runtime,
            Some(json!({})),
        )
        .await;
    assert_eq!(no_args.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn without_a_host_every_tool_is_an_error_the_agent_can_read() {
    let w = world().await;
    let (runtime, run, _) = started_run(&w).await;
    let reply = w
        .call(
            Method::POST,
            &format!("/v1/runs/{run}/tools/get_ticket"),
            &runtime,
            Some(json!({"arguments": null})),
        )
        .await;
    assert_eq!(
        (reply.status, reply.body["is_error"].as_bool()),
        (StatusCode::OK, Some(true))
    );
}

// ---- the user's routes

#[tokio::test]
async fn projects_tickets_and_threads_through_the_user_routes() {
    let w = world().await;
    let created = w
        .call(
            Method::POST,
            "/v1/projects/fogon/tickets",
            &w.user,
            Some(json!({"title": "Fix it", "description": "details"})),
        )
        .await;
    assert_eq!(
        (created.status, created.body["ticket"]["status"].as_str()),
        (StatusCode::CREATED, Some("backlog"))
    );
    let key = created.body["ticket"]["key"].as_str().unwrap().to_owned();
    let listed = w
        .call(
            Method::GET,
            "/v1/projects/fogon/tickets?status=backlog",
            &w.user,
            None,
        )
        .await;
    assert_eq!(listed.body["tickets"].as_array().unwrap().len(), 1);
    let none = w
        .call(
            Method::GET,
            "/v1/projects/fogon/tickets?status=done",
            &w.user,
            None,
        )
        .await;
    assert_eq!(none.body["tickets"], json!([]));
    let bad_status = w
        .call(
            Method::GET,
            "/v1/projects/fogon/tickets?status=sleeping",
            &w.user,
            None,
        )
        .await;
    assert_eq!(bad_status.status, StatusCode::BAD_REQUEST);
    let queued = w
        .call(
            Method::PATCH,
            &format!("/v1/tickets/{key}"),
            &w.user,
            Some(json!({"status": "todo"})),
        )
        .await;
    assert_eq!(queued.body["status"], "todo");
    let runs = w
        .call(
            Method::GET,
            &format!("/v1/tickets/{key}/runs"),
            &w.user,
            None,
        )
        .await;
    assert_eq!(runs.body["runs"][0]["status"], "queued");
    let illegal = w
        .call(
            Method::PATCH,
            &format!("/v1/tickets/{key}"),
            &w.user,
            Some(json!({"status": "done"})),
        )
        .await;
    assert_eq!(
        (illegal.status, illegal.code()),
        (StatusCode::CONFLICT, "invalid_transition")
    );
    let message = w
        .call(
            Method::POST,
            &format!("/v1/tickets/{key}/messages"),
            &w.user,
            Some(json!({"text": "and this", "submission_id": "s-1"})),
        )
        .await;
    assert_eq!(message.status, StatusCode::CREATED);
    let replay = w
        .call(
            Method::POST,
            &format!("/v1/tickets/{key}/messages"),
            &w.user,
            Some(json!({"text": "and this", "submission_id": "s-1"})),
        )
        .await;
    assert_eq!(
        (replay.status, replay.body["replayed"].as_bool()),
        (StatusCode::OK, Some(true))
    );
    let thread = w
        .call(
            Method::GET,
            &format!("/v1/tickets/{key}/messages?after=0&limit=10"),
            &w.user,
            None,
        )
        .await;
    assert_eq!(thread.body["messages"].as_array().unwrap().len(), 1);
    assert_eq!(
        w.call(Method::GET, "/v1/tickets/NOPE-1", &w.user, None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        w.call(Method::GET, "/v1/tickets/not-a-key", &w.user, None)
            .await
            .code(),
        "invalid_key"
    );
    let empty = w
        .call(
            Method::POST,
            "/v1/projects/fogon/messages",
            &w.user,
            Some(json!({"text": "   "})),
        )
        .await;
    assert_eq!(empty.code(), "empty_message");
    let projects = w.call(Method::GET, "/v1/projects", &w.user, None).await;
    assert_eq!(projects.body["projects"][0]["key_prefix"], "FOGO");
    let mismatch = w
        .call(
            Method::PUT,
            "/v1/projects/other",
            &w.user,
            Some(projects.body["projects"][0].clone()),
        )
        .await;
    assert_eq!(mismatch.status, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn no_error_leaks_a_token_or_an_internal() {
    let w = world().await;
    let (runtime, _) = w.register("mac").await;
    let mut bodies = String::new();
    for reply in [
        w.call(Method::GET, "/v1/tickets/FOGO-9", &w.user, None)
            .await,
        w.call(Method::GET, "/v1/tickets/FOGO-9", &runtime, None)
            .await,
        w.send(build(
            Method::GET,
            "/v1/projects",
            Some(&runtime),
            Some("9"),
            None,
        ))
        .await,
        w.call(
            Method::POST,
            "/v1/runs/zz/events",
            &runtime,
            Some(json!({"events": []})),
        )
        .await,
    ] {
        bodies += &reply.body.to_string();
    }
    for secret in [&w.admin, &w.user, &runtime] {
        assert!(!bodies.contains(secret.as_str()));
    }
}
