//! GitHub webhooks on the wire (S13, D159, T8.1): a correctly signed delivery of a configured
//! trigger makes exactly one ticket for its agent with a run queued; anything unsigned, wrongly
//! signed or for an unknown trigger is refused with no side effect; a redelivery makes nothing;
//! an event the trigger does not list is ignored. The signatures are computed here with the
//! RFC 2104 construction over `sha2`, independent of the code under test. Real GitHub deliveries
//! cannot be proven in a test: these are HTTP requests with computed signatures.
#![allow(
    clippy::assert_is_empty,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::{Reply, World, world};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::fmt::Write as _;
use tower::ServiceExt;

fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    let mut block = [0_u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = block
        .iter()
        .map(|b| b ^ 0x36)
        .chain(message.iter().copied())
        .collect();
    let inner = Sha256::digest(&inner);
    let outer: Vec<u8> = block
        .iter()
        .map(|b| b ^ 0x5c)
        .chain(inner.iter().copied())
        .collect();
    Sha256::digest(&outer)
        .iter()
        .fold(String::new(), |mut out, b| {
            let _ = write!(out, "{b:02x}");
            out
        })
}

fn sign(secret: &str, body: &[u8]) -> String {
    format!("sha256={}", hmac_sha256_hex(secret.as_bytes(), body))
}

fn issue_payload(action: &str, repo: &str) -> Value {
    json!({
        "action": action,
        "issue": {
            "number": 7,
            "title": "It breaks on Safari",
            "body": "Steps: open the page.",
            "html_url": format!("https://github.com/{repo}/issues/7")
        },
        "repository": {"full_name": repo},
        "sender": {"login": "ana"}
    })
}

struct Delivery<'a> {
    path: &'a str,
    event: &'a str,
    id: &'a str,
    body: Vec<u8>,
    signature: Option<String>,
}

async fn deliver(w: &World, delivery: Delivery<'_>) -> Reply {
    let mut request = Request::builder()
        .method(Method::POST)
        .uri(delivery.path)
        .header("content-type", "application/json")
        .header("x-github-event", delivery.event)
        .header("x-github-delivery", delivery.id);
    if let Some(signature) = &delivery.signature {
        request = request.header("x-hub-signature-256", signature);
    }
    let response = w
        .router
        .clone()
        .oneshot(request.body(Body::from(delivery.body)).expect("request"))
        .await
        .expect("response");
    let (parts, body) = response.into_parts();
    let bytes = body.collect().await.expect("body").to_bytes();
    Reply {
        status: parts.status,
        headers: parts.headers,
        body: serde_json::from_slice(&bytes).unwrap_or(Value::Null),
    }
}

/// Agent `dev` assigned to `fogon`, and the trigger `issues`; returns its webhook secret.
async fn configured(w: &World) -> String {
    let agent = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "dev"})),
        )
        .await;
    assert_eq!(agent.status, StatusCode::CREATED, "{:?}", agent.body);
    let assigned = w
        .call(Method::PUT, "/v1/projects/fogon/agents/dev", &w.admin, None)
        .await;
    assert!(assigned.status.is_success(), "{:?}", assigned.body);
    let made = w
        .call(
            Method::PUT,
            "/v1/triggers/issues",
            &w.admin,
            Some(json!({
                "source": "github",
                "agent": "dev",
                "project": "fogon",
                "repos": ["acme/web"],
                "events": ["issues.opened"]
            })),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    made.body["secret"]
        .as_str()
        .expect("the secret, once")
        .to_owned()
}

const HOOK: &str = "/v1/workspaces/default/triggers/issues/github";

async fn tickets(w: &World) -> Vec<Value> {
    let listed = w
        .call(Method::GET, "/v1/projects/fogon/tickets", &w.admin, None)
        .await;
    assert_eq!(listed.status, StatusCode::OK, "{:?}", listed.body);
    listed.body["tickets"].as_array().expect("tickets").clone()
}

fn signed(secret: &str, id: &'static str, payload: &Value) -> Delivery<'static> {
    let body = payload.to_string().into_bytes();
    Delivery {
        path: HOOK,
        event: "issues",
        id,
        signature: Some(sign(secret, &body)),
        body,
    }
}

#[tokio::test]
async fn a_signed_delivery_makes_one_ticket_for_the_configured_agent_with_a_run_queued() {
    let w = world().await;
    let secret = configured(&w).await;
    let reply = deliver(
        &w,
        signed(&secret, "d-1", &issue_payload("opened", "acme/web")),
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.body);
    assert_eq!(reply.body["status"], "created");
    let all = tickets(&w).await;
    assert_eq!(all.len(), 1, "{all:?}");
    let ticket = &all[0];
    assert_eq!(ticket["key"], reply.body["ticket"]);
    assert_eq!(ticket["origin"], "trigger");
    assert_eq!(ticket["agent"], "dev");
    assert_eq!(ticket["status"], "todo");
    assert_eq!(ticket["title"], "acme/web: It breaks on Safari");
    assert!(
        ticket["description"]
            .as_str()
            .unwrap()
            .contains("https://github.com/acme/web/issues/7")
    );
    let runs = w
        .call(
            Method::GET,
            &format!("/v1/tickets/{}/runs", ticket["key"].as_str().unwrap()),
            &w.admin,
            None,
        )
        .await;
    assert_eq!(
        runs.body["runs"].as_array().unwrap().len(),
        1,
        "{:?}",
        runs.body
    );
    assert_eq!(runs.body["runs"][0]["status"], "queued");
    assert_eq!(runs.body["runs"][0]["agent"], "dev");
}

#[tokio::test]
async fn an_unsigned_or_wrongly_signed_delivery_is_refused_and_makes_nothing() {
    let w = world().await;
    let secret = configured(&w).await;
    let payload = issue_payload("opened", "acme/web");
    let body = payload.to_string().into_bytes();
    let cases: Vec<(&str, Option<String>)> = vec![
        ("unsigned", None),
        ("another secret", Some(sign("not-the-secret", &body))),
        ("another body", Some(sign(&secret, b"{}"))),
        ("no prefix", Some(hmac_sha256_hex(secret.as_bytes(), &body))),
        (
            "wrong algorithm",
            Some(format!(
                "sha1={}",
                hmac_sha256_hex(secret.as_bytes(), &body)
            )),
        ),
        ("not hex", Some("sha256=zz".to_owned())),
        ("empty", Some(String::new())),
    ];
    for (what, signature) in cases {
        let reply = deliver(
            &w,
            Delivery {
                path: HOOK,
                event: "issues",
                id: "d-bad",
                body: body.clone(),
                signature,
            },
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::UNAUTHORIZED,
            "{what}: {:?}",
            reply.body
        );
    }
    assert_eq!(tickets(&w).await.len(), 0);
    // The refused deliveries left no record: the same id, signed, still works.
    let reply = deliver(&w, signed(&secret, "d-bad", &payload)).await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.body);
}

#[tokio::test]
async fn a_delivery_for_an_unknown_trigger_is_refused_as_an_unsigned_one() {
    let w = world().await;
    let secret = configured(&w).await;
    let body = issue_payload("opened", "acme/web").to_string().into_bytes();
    let reply = deliver(
        &w,
        Delivery {
            path: "/v1/workspaces/default/triggers/nope/github",
            event: "issues",
            id: "d-1",
            signature: Some(sign(&secret, &body)),
            body,
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED, "{:?}", reply.body);
    assert_eq!(tickets(&w).await.len(), 0);
}

#[tokio::test]
async fn a_redelivery_makes_no_second_ticket() {
    let w = world().await;
    let secret = configured(&w).await;
    let payload = issue_payload("opened", "acme/web");
    let first = deliver(&w, signed(&secret, "d-1", &payload)).await;
    assert_eq!(first.status, StatusCode::CREATED);
    let again = deliver(&w, signed(&secret, "d-1", &payload)).await;
    assert_eq!(again.status, StatusCode::OK, "{:?}", again.body);
    assert_eq!(again.body["status"], "replayed");
    assert_eq!(again.body["ticket"], first.body["ticket"]);
    assert_eq!(tickets(&w).await.len(), 1);
}

#[tokio::test]
async fn events_the_trigger_does_not_list_are_ignored_with_202() {
    let w = world().await;
    let secret = configured(&w).await;
    // A listed kind with an action it does not list.
    let closed = deliver(
        &w,
        signed(&secret, "d-1", &issue_payload("closed", "acme/web")),
    )
    .await;
    assert_eq!(closed.status, StatusCode::ACCEPTED, "{:?}", closed.body);
    assert_eq!(closed.body["status"], "ignored");
    // Another repository.
    let elsewhere = deliver(
        &w,
        signed(&secret, "d-2", &issue_payload("opened", "acme/api")),
    )
    .await;
    assert_eq!(elsewhere.status, StatusCode::ACCEPTED);
    // A kind nobody maps (a push), signed.
    let push_body = json!({"ref": "refs/heads/main", "repository": {"full_name": "acme/web"}})
        .to_string()
        .into_bytes();
    let push = deliver(
        &w,
        Delivery {
            path: HOOK,
            event: "push",
            id: "d-3",
            signature: Some(sign(&secret, &push_body)),
            body: push_body,
        },
    )
    .await;
    assert_eq!(push.status, StatusCode::ACCEPTED, "{:?}", push.body);
    assert_eq!(tickets(&w).await.len(), 0);
}

#[tokio::test]
async fn a_signed_ping_is_answered_and_makes_nothing() {
    let w = world().await;
    let secret = configured(&w).await;
    let body = json!({"zen": "Keep it logically awesome."})
        .to_string()
        .into_bytes();
    let reply = deliver(
        &w,
        Delivery {
            path: HOOK,
            event: "ping",
            id: "d-ping",
            signature: Some(sign(&secret, &body)),
            body,
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    assert_eq!(tickets(&w).await.len(), 0);
}

#[tokio::test]
async fn a_body_over_the_cap_is_refused_before_anything_is_made() {
    let w = world().await;
    let secret = configured(&w).await;
    let body = vec![b'x'; 2 * 1024 * 1024];
    let reply = deliver(
        &w,
        Delivery {
            path: HOOK,
            event: "issues",
            id: "d-big",
            signature: Some(sign(&secret, &body)),
            body,
        },
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::PAYLOAD_TOO_LARGE,
        "{:?}",
        reply.body
    );
    assert_eq!(tickets(&w).await.len(), 0);
}

#[tokio::test]
async fn a_rotated_secret_replaces_the_old_one_and_the_list_never_shows_a_secret() {
    let w = world().await;
    let secret = configured(&w).await;
    let rotated = w
        .call(Method::POST, "/v1/triggers/issues/secret", &w.admin, None)
        .await;
    assert_eq!(rotated.status, StatusCode::OK, "{:?}", rotated.body);
    let fresh = rotated.body["secret"].as_str().expect("secret").to_owned();
    assert_ne!(fresh, secret);
    let payload = issue_payload("opened", "acme/web");
    let old = deliver(&w, signed(&secret, "d-1", &payload)).await;
    assert_eq!(old.status, StatusCode::UNAUTHORIZED);
    let new = deliver(&w, signed(&fresh, "d-1", &payload)).await;
    assert_eq!(new.status, StatusCode::CREATED, "{:?}", new.body);
    let listed = w.call(Method::GET, "/v1/triggers", &w.admin, None).await;
    assert_eq!(listed.status, StatusCode::OK);
    let shown = listed.body.to_string();
    assert!(
        !shown.contains(&secret) && !shown.contains(&fresh),
        "{shown}"
    );
    assert_eq!(listed.body["triggers"][0]["name"], "issues");
    let one = w
        .call(Method::GET, "/v1/triggers/issues", &w.admin, None)
        .await;
    assert!(!one.body.to_string().contains(&fresh));
    // Applying again keeps the secret and does not show it.
    let again = w
        .call(
            Method::PUT,
            "/v1/triggers/issues",
            &w.admin,
            Some(json!({
                "source": "github", "agent": "dev", "project": "fogon",
                "events": ["issues.opened", "issues.reopened"]
            })),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK, "{:?}", again.body);
    assert!(again.body.get("secret").is_none_or(Value::is_null));
    let still = deliver(&w, signed(&fresh, "d-2", &payload)).await;
    assert_eq!(still.status, StatusCode::CREATED, "{:?}", still.body);
}

#[tokio::test]
async fn only_an_admin_manages_triggers_and_deleting_one_closes_its_webhook() {
    let w = world().await;
    let secret = configured(&w).await;
    let body =
        json!({"source": "github", "agent": "dev", "project": "fogon", "events": ["issues"]});
    let denied = w
        .call(Method::PUT, "/v1/triggers/other", &w.user, Some(body))
        .await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN);
    let bad = w
        .call(
            Method::PUT,
            "/v1/triggers/other",
            &w.admin,
            Some(json!({"source": "github", "agent": "ghost", "project": "fogon", "events": ["issues"]})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::NOT_FOUND, "{:?}", bad.body);
    let gone = w
        .call(Method::DELETE, "/v1/triggers/issues", &w.admin, None)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let reply = deliver(
        &w,
        signed(&secret, "d-1", &issue_payload("opened", "acme/web")),
    )
    .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        w.call(Method::DELETE, "/v1/triggers/issues", &w.admin, None)
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn a_comment_on_an_issue_is_an_event_with_the_comments_text() {
    let w = world().await;
    let made = {
        let _ = configured(&w).await;
        w.call(
            Method::PUT,
            "/v1/triggers/comments",
            &w.admin,
            Some(json!({
                "source": "github", "agent": "dev", "project": "fogon",
                "events": ["issue_comment.created"],
                "title": "Comment on #{{number}}"
            })),
        )
        .await
    };
    let secret = made.body["secret"].as_str().expect("secret").to_owned();
    let payload = json!({
        "action": "created",
        "issue": {"number": 7, "title": "It breaks", "html_url": "https://github.com/acme/web/issues/7"},
        "comment": {"body": "me too", "html_url": "https://github.com/acme/web/issues/7#c1"},
        "repository": {"full_name": "acme/web"},
        "sender": {"login": "bo"}
    });
    let body = payload.to_string().into_bytes();
    let reply = deliver(
        &w,
        Delivery {
            path: "/v1/workspaces/default/triggers/comments/github",
            event: "issue_comment",
            id: "c-1",
            signature: Some(sign(&secret, &body)),
            body,
        },
    )
    .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.body);
    let all = tickets(&w).await;
    assert_eq!(all[0]["title"], "Comment on #7");
    assert!(all[0]["description"].as_str().unwrap().contains("me too"));
}

#[tokio::test]
async fn the_routes_that_were_there_still_answer() {
    let w = world().await;
    assert_eq!(
        w.call(Method::GET, "/v1/agents", &w.admin, None)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        w.call(Method::GET, "/v1/projects/fogon/tickets", &w.admin, None)
            .await
            .status,
        StatusCode::OK
    );
    let made = w
        .call(
            Method::POST,
            "/v1/projects/fogon/tickets",
            &w.admin,
            Some(json!({"title": "by hand", "origin": "api"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    assert_eq!(made.body["ticket"]["origin"], "api");
}
