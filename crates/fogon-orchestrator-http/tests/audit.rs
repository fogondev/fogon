//! The audit trail (S3, D140): every state-changing request records who did it, refused ones too;
//! reads record nothing; no body and no secret is kept; an administrator reads its workspace's
//! entries and the operator the operator-level ones with `default`'s.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use std::path::Path;

use axum::http::{Method, StatusCode};
use common::{World, world};
use fogon_core::work::application::TokenKind;
use fogon_core::work::domain::WorkspaceName;
use serde_json::{Value, json};

fn entries(w: &World) -> Vec<fogon_core::work::application::AuditEntry> {
    w.audit_log.entries()
}

async fn read(w: &World, token: &str, uri: &str) -> Vec<Value> {
    let reply = w.call(Method::GET, uri, token, None).await;
    assert_eq!(reply.status, StatusCode::OK, "{:?}", reply.body);
    reply.body["entries"].as_array().expect("entries").clone()
}

async fn alice(w: &World) -> String {
    w.auth
        .issue_in(
            TokenKind::Admin,
            Some(&WorkspaceName::default()),
            "alice",
            None,
        )
        .await
        .expect("alice")
        .secret
}

#[tokio::test]
async fn a_write_records_who_did_what_and_where() {
    let w = world().await;
    let alice = alice(&w).await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &alice,
            Some(json!({"name": "reviewer"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    let all = entries(&w);
    assert_eq!(all.len(), 1, "{all:?}");
    let entry = &all[0];
    assert_eq!(entry.actor.label, "alice");
    assert_eq!(entry.actor.kind.as_str(), "admin");
    assert_ne!(entry.actor.id, "");
    assert_eq!(entry.action, "agent.create");
    assert_eq!(entry.subject, "reviewer");
    assert_eq!(entry.workspace, Some(WorkspaceName::default()));
    assert_eq!(entry.at, 1_000_000);
    assert_eq!(
        entry.outcome,
        fogon_core::work::application::AuditOutcome::Ok
    );
    // The same write through the namespaced path names the same workspace.
    let edited = w
        .call(
            Method::DELETE,
            "/v1/workspaces/default/agents/reviewer",
            &alice,
            None,
        )
        .await;
    assert_eq!(edited.status, StatusCode::NO_CONTENT);
    let all = entries(&w);
    assert_eq!(all[1].action, "agent.delete");
    assert_eq!(all[1].subject, "reviewer");
}

#[tokio::test]
async fn a_refused_write_is_recorded_as_refused() {
    let w = world().await;
    // A member may not write an agent: 403.
    let forbidden = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.user,
            Some(json!({"name": "sneaky"})),
        )
        .await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);
    // Another workspace is 404 and lands in the caller's own workspace, not the target's.
    let acme = w.workspace("acme").await;
    let hidden = w
        .call(
            Method::DELETE,
            "/v1/workspaces/default/agents/reviewer",
            &acme,
            None,
        )
        .await;
    assert_eq!(hidden.status, StatusCode::NOT_FOUND);
    // A conflict.
    let first = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "dup"})),
        )
        .await;
    assert_eq!(first.status, StatusCode::CREATED);
    let second = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "dup"})),
        )
        .await;
    assert_eq!(second.status, StatusCode::CONFLICT);

    let all = entries(&w);
    let member = &all[0];
    assert_eq!(member.actor.kind.as_str(), "member");
    assert_eq!(member.actor.label, "app");
    assert_eq!(member.action, "agent.create");
    assert_eq!(
        member.outcome,
        fogon_core::work::application::AuditOutcome::Refused(403)
    );
    assert_eq!(member.workspace, Some(WorkspaceName::default()));
    let cross = &all[1];
    assert_eq!(cross.action, "agent.delete");
    assert_eq!(cross.workspace, Some(WorkspaceName::new("acme").unwrap()));
    assert_eq!(
        cross.outcome,
        fogon_core::work::application::AuditOutcome::Refused(404)
    );
    assert_eq!(
        all[3].outcome,
        fogon_core::work::application::AuditOutcome::Refused(409)
    );
    // What the admin of `default` reads does not hold the other workspace's refusal.
    let seen = read(&w, &w.admin, "/v1/audit").await;
    assert!(seen.iter().all(|e| e["workspace"] == "default"), "{seen:?}");
}

#[tokio::test]
async fn reads_record_nothing_and_neither_does_a_call_without_a_good_token() {
    let w = world().await;
    for uri in [
        "/v1/projects",
        "/v1/agents",
        "/v1/agent-templates",
        "/v1/runtimes",
        "/v1/stats",
        "/v1/tickets/FOGO-1",
        "/v1/audit",
    ] {
        let _ = w.call(Method::GET, uri, &w.admin, None).await;
    }
    let unauthenticated = w
        .send(common::build(
            Method::POST,
            "/v1/agents",
            Some("not-a-token"),
            Some("1"),
            Some(&json!({"name": "x"})),
        ))
        .await;
    assert_eq!(unauthenticated.status, StatusCode::UNAUTHORIZED);
    assert_eq!(entries(&w), vec![]);
}

#[tokio::test]
async fn the_audit_is_for_an_administrator_of_the_workspace_or_the_operator() {
    let w = world().await;
    let forbidden = w.call(Method::GET, "/v1/audit", &w.user, None).await;
    assert_eq!(forbidden.status, StatusCode::FORBIDDEN);
    let acme = w.workspace("acme").await;
    let _ = w
        .call(
            Method::POST,
            "/v1/agents",
            &acme,
            Some(json!({"name": "a1"})),
        )
        .await;
    let _ = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "d1"})),
        )
        .await;
    let mine = read(&w, &acme, "/v1/audit").await;
    let named = read(&w, &acme, "/v1/workspaces/acme/audit").await;
    assert_eq!(mine, named, "the alias is the caller's own workspace");
    let subjects: Vec<_> = mine
        .iter()
        .map(|e| e["subject"].as_str().unwrap())
        .collect();
    assert_eq!(subjects, ["a1"], "only acme's entries");
    // Another workspace's audit is 404 to an administrator of this one.
    let other = w
        .call(Method::GET, "/v1/workspaces/acme/audit", &w.admin, None)
        .await;
    assert_eq!(other.status, StatusCode::NOT_FOUND);
    // The operator reads any workspace.
    let by_operator = read(&w, &w.operator, "/v1/workspaces/acme/audit").await;
    assert_eq!(by_operator, mine);
}

#[tokio::test]
async fn operator_level_entries_show_to_the_operator_under_default() {
    let w = world().await;
    let made = w
        .call(
            Method::POST,
            "/v1/workspaces",
            &w.operator,
            Some(json!({"name": "beta"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED, "{:?}", made.body);
    let _ = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "d1"})),
        )
        .await;
    let operator = read(&w, &w.operator, "/v1/audit").await;
    let actions: Vec<_> = operator
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(
        actions,
        ["agent.create", "workspace.create"],
        "newest first"
    );
    assert_eq!(operator[1]["workspace"], Value::Null);
    assert_eq!(operator[1]["subject"], "beta");
    assert_eq!(operator[1]["actor_kind"], "operator");
    assert_eq!(operator[1]["actor_label"], "operator");
    // An administrator of `default` does not see the operator's entries.
    let admin = read(&w, &w.admin, "/v1/audit").await;
    assert_eq!(admin.len(), 1);
    // Nor does a named workspace's view of the operator.
    let beta = read(&w, &w.operator, "/v1/workspaces/beta/audit").await;
    assert_eq!(beta, Vec::<Value>::new());
}

#[tokio::test]
async fn a_page_is_newest_first_with_a_limit_and_a_cursor() {
    let w = world().await;
    for name in ["a1", "a2", "a3"] {
        let _ = w
            .call(
                Method::POST,
                "/v1/agents",
                &w.admin,
                Some(json!({"name": name})),
            )
            .await;
    }
    let first = w
        .call(Method::GET, "/v1/audit?limit=2", &w.admin, None)
        .await;
    let page = first.body["entries"].as_array().unwrap();
    assert_eq!(page.len(), 2);
    assert_eq!(page[0]["subject"], "a3");
    let before = page[1]["id"].as_u64().unwrap();
    let next = w
        .call(
            Method::GET,
            &format!("/v1/audit?limit=2&before={before}"),
            &w.admin,
            None,
        )
        .await;
    let rest = next.body["entries"].as_array().unwrap();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0]["subject"], "a1");
}

#[tokio::test]
async fn no_secret_and_no_body_text_is_ever_kept() {
    let w = world().await;
    let body_text = "TOPSECRET-instructions-text";
    let created = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "writer", "instructions": body_text})),
        )
        .await;
    assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.body);
    let token = w
        .call(
            Method::POST,
            "/v1/tokens",
            &w.admin,
            Some(json!({"label": "label-of-new"})),
        )
        .await;
    assert_eq!(token.status, StatusCode::CREATED, "{:?}", token.body);
    let new_secret = token.body["token"].as_str().expect("secret").to_owned();
    let registration = w.registration_token().await;
    let _ = w.register("a-runtime").await;
    let _ = w
        .call(
            Method::POST,
            "/v1/projects/fogon/messages",
            &w.admin,
            Some(json!({"text": "MESSAGE-body-text", "submission_id": "s1"})),
        )
        .await;
    let all = entries(&w);
    assert!(all.len() >= 5, "{all:?}");
    let kept = format!("{all:?}");
    let wire = {
        let reply = w.call(Method::GET, "/v1/audit", &w.admin, None).await;
        reply.body.to_string()
    };
    for secret in [
        body_text,
        "MESSAGE-body-text",
        new_secret.as_str(),
        registration.as_str(),
        w.admin.as_str(),
        w.user.as_str(),
        w.operator.as_str(),
    ] {
        assert!(!kept.contains(secret), "{secret} in {kept}");
        assert!(!wire.contains(secret), "{secret} in {wire}");
    }
}

fn contract() -> Value {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.fogon/contracts/orchestrator.yaml");
    serde_saphyr::from_str(&std::fs::read_to_string(path).expect("the contract file"))
        .expect("valid YAML")
}

/// The runtime's own protocol: what a runtime does while it works is not audited (heartbeats and
/// events are not state changes anybody answers for). Every other write is.
const UNAUDITED: [(&str, &str); 7] = [
    // GitHub's webhook has no caller to attribute: it proves itself with a signature.
    ("POST", "/v1/workspaces/{ws}/triggers/{name}/github"),
    ("POST", "/v1/runtime/claim"),
    ("POST", "/v1/runtime/heartbeat"),
    ("POST", "/v1/runs/{run}/start"),
    ("POST", "/v1/runs/{run}/events"),
    ("POST", "/v1/runs/{run}/tools/{tool}"),
    ("POST", "/v1/runs/{run}/complete"),
];

#[tokio::test]
async fn every_write_route_of_the_contract_records_an_entry() {
    let w = world().await;
    let contract = contract();
    let mut walked = 0;
    for (path, item) in contract["paths"].as_object().expect("paths") {
        for (method, _) in item.as_object().expect("item") {
            let upper = method.to_ascii_uppercase();
            if !["POST", "PUT", "PATCH", "DELETE"].contains(&upper.as_str()) {
                continue;
            }
            let unaudited = UNAUDITED.contains(&(upper.as_str(), path.as_str()));
            let uri = path
                .replace("{ws}", "default")
                .replace("{project}", "fogon")
                .replace("{key}", "FOGO-1")
                .replace("{agent}", "reviewer")
                .replace("{scope}", "project:fogon")
                .replace("{name}", "API_KEY")
                .replace("{runtime}", "nope")
                .replace("{run}", "run-1")
                .replace("{tool}", "tool")
                .replace("{conversation}", "nope")
                .replace("{id}", "nope");
            let before = entries(&w).len();
            let reply = w
                .call(
                    Method::from_bytes(upper.as_bytes()).expect("method"),
                    &uri,
                    &w.operator,
                    Some(json!({})),
                )
                .await;
            let after = entries(&w);
            if unaudited {
                assert_eq!(after.len(), before, "{upper} {path} is not audited");
                continue;
            }
            assert_eq!(
                after.len(),
                before + 1,
                "{upper} {path} wrote no entry (status {})",
                reply.status
            );
            let entry = after.last().unwrap();
            assert!(
                !entry.action.starts_with("unmapped"),
                "{upper} {path} has no stable action name: {}",
                entry.action
            );
            assert_eq!(entry.actor.label, "operator");
            walked += 1;
        }
    }
    assert!(walked >= 30, "the walk saw only {walked} write routes");
}

/// A log that cannot be written.
struct Broken;

#[async_trait::async_trait]
impl fogon_core::work::application::AuditLog for Broken {
    async fn append(
        &self,
        _: &fogon_core::work::application::AuditEntry,
    ) -> Result<(), fogon_core::work::application::WorkError> {
        Err(fogon_core::work::application::WorkError::Unavailable(
            "disk full".to_owned(),
        ))
    }

    async fn list(
        &self,
        _: &fogon_core::work::application::AuditQuery,
    ) -> Result<
        Vec<fogon_core::work::application::AuditEntry>,
        fogon_core::work::application::WorkError,
    > {
        Ok(Vec::new())
    }
}

#[tokio::test]
async fn a_write_answers_exactly_as_before_whatever_the_audit_does() {
    use tower::ServiceExt;
    let w = world().await;
    let plain = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "reviewer"})),
        )
        .await;
    let broken = w
        .api
        .clone()
        .with_audit_log(std::sync::Arc::new(Broken))
        .router();
    let request = |name: &str| {
        common::build(
            Method::POST,
            "/v1/agents",
            Some(&w.admin),
            Some("1"),
            Some(&json!({"name": name})),
        )
    };
    let answered = broken.clone().oneshot(request("other")).await.unwrap();
    assert_eq!(answered.status(), plain.status);
    assert_eq!(answered.status(), StatusCode::CREATED);
    // The same refusal as without the layer's trail: the conflict is still a 409 with its code.
    let again = broken.oneshot(request("other")).await.unwrap();
    assert_eq!(again.status(), StatusCode::CONFLICT);
    // Responses keep their protocol headers; nothing of the audit leaks into them.
    assert_eq!(again.headers()["fogon-protocol"], "1");
    assert!(
        again
            .headers()
            .keys()
            .all(|k| !k.as_str().contains("audit"))
    );
}
