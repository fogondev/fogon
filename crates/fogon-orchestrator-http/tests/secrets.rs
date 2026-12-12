//! Secrets on the wire (S6, D143, T3.3): the orchestrator keeps ciphertext only, lists names and
//! runtimes but never a ciphertext, a runtime reads only its own, and another workspace sees none.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

mod common;

use axum::http::{Method, StatusCode};
use common::{World, world};
use serde_json::{Value, json};

const KEY_A: &str = "age1qqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqq";

fn armored(body: &str) -> String {
    format!("-----BEGIN AGE ENCRYPTED FILE-----\n{body}\n-----END AGE ENCRYPTED FILE-----\n")
}

async fn put(w: &World, token: &str, uri: &str, ciphertexts: Value) -> common::Reply {
    w.call(
        Method::PUT,
        uri,
        token,
        Some(json!({"ciphertexts": ciphertexts})),
    )
    .await
}

#[tokio::test]
async fn an_admin_stores_lists_and_deletes_a_secret_and_the_list_never_shows_a_ciphertext() {
    let w = world().await;
    w.register("mac").await;
    w.register("vps").await;
    let stored = put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"mac": armored("CIPHER-FOR-MAC"), "vps": armored("CIPHER-FOR-VPS")}),
    )
    .await;
    assert_eq!(stored.status, StatusCode::OK, "{:?}", stored.body);
    assert_eq!(stored.body["runtimes"], json!(["mac", "vps"]));
    let listed = w.call(Method::GET, "/v1/secrets", &w.admin, None).await;
    assert_eq!(listed.status, StatusCode::OK);
    assert_eq!(listed.body["secrets"][0]["scope"], "project:fogon");
    assert_eq!(listed.body["secrets"][0]["name"], "API_KEY");
    let shown = listed.body.to_string();
    assert!(
        !shown.contains("CIPHER") && !shown.contains("BEGIN AGE"),
        "{shown}"
    );
    assert!(!stored.body.to_string().contains("CIPHER"));
    let gone = w
        .call(
            Method::DELETE,
            "/v1/secrets/project:fogon/API_KEY",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let again = w
        .call(
            Method::DELETE,
            "/v1/secrets/project:fogon/API_KEY",
            &w.admin,
            None,
        )
        .await;
    assert_eq!(again.status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn only_an_admin_manages_secrets_and_a_runtime_has_no_way_to_list_them() {
    let w = world().await;
    let (runtime, _) = w.register("mac").await;
    for token in [&w.user, &runtime] {
        let list = w.call(Method::GET, "/v1/secrets", token, None).await;
        assert_eq!(list.status, StatusCode::FORBIDDEN);
        let write = put(
            &w,
            token,
            "/v1/secrets/project:fogon/API_KEY",
            json!({"mac": armored("X")}),
        )
        .await;
        assert_eq!(write.status, StatusCode::FORBIDDEN);
    }
}

#[tokio::test]
async fn a_plaintext_a_stranger_runtime_and_a_missing_scope_are_refused_and_nothing_is_kept() {
    let w = world().await;
    w.register("mac").await;
    let plain = put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"mac": "hunter2-plaintext"}),
    )
    .await;
    assert_eq!(plain.status, StatusCode::BAD_REQUEST);
    assert!(!plain.body.to_string().contains("hunter2"), "never echoed");
    let stranger = put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"ghost": armored("X")}),
    )
    .await;
    assert_eq!(stranger.status, StatusCode::BAD_REQUEST);
    let no_scope = put(
        &w,
        &w.admin,
        "/v1/secrets/agent:nobody/API_KEY",
        json!({"mac": armored("X")}),
    )
    .await;
    assert_eq!(no_scope.status, StatusCode::NOT_FOUND);
    let bad_name = put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/FOGON_TOKEN",
        json!({"mac": armored("X")}),
    )
    .await;
    assert_eq!(bad_name.status, StatusCode::BAD_REQUEST);
    let bad_scope = put(
        &w,
        &w.admin,
        "/v1/secrets/team:fogon/API_KEY",
        json!({"mac": armored("X")}),
    )
    .await;
    assert_eq!(bad_scope.status, StatusCode::BAD_REQUEST);
    let listed = w.call(Method::GET, "/v1/secrets", &w.admin, None).await;
    assert_eq!(listed.body["secrets"], json!([]));
    assert!(!w.secret_store.dump().contains("hunter2"));
}

#[tokio::test]
async fn another_workspace_neither_sees_nor_touches_the_secrets_of_this_one() {
    let w = world().await;
    w.register("mac").await;
    put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"mac": armored("DEFAULT-CIPHER")}),
    )
    .await;
    let acme = w.workspace("acme").await;
    let seen = w.call(Method::GET, "/v1/secrets", &acme, None).await;
    assert_eq!(seen.body["secrets"], json!([]));
    // Its own admin cannot address default's project or runtime, by alias or by namespace.
    let write = put(
        &w,
        &acme,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"mac": armored("EVIL")}),
    )
    .await;
    assert_eq!(write.status, StatusCode::NOT_FOUND);
    let namespaced = w
        .call(Method::GET, "/v1/workspaces/default/secrets", &acme, None)
        .await;
    assert_eq!(namespaced.status, StatusCode::NOT_FOUND);
    let delete = w
        .call(
            Method::DELETE,
            "/v1/secrets/project:fogon/API_KEY",
            &acme,
            None,
        )
        .await;
    assert_eq!(delete.status, StatusCode::NOT_FOUND);
    let still = w.call(Method::GET, "/v1/secrets", &w.admin, None).await;
    assert_eq!(still.body["secrets"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn a_claimed_run_gets_only_its_own_ciphertext_and_a_stranger_cannot_ask() {
    let w = world().await;
    let (mac, _) = w.register("mac").await;
    let (vps, _) = w.register("vps").await;
    put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"mac": armored("CIPHER-FOR-MAC"), "vps": armored("CIPHER-FOR-VPS")}),
    )
    .await;
    put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/ONLY_VPS",
        json!({"vps": armored("ONLY-FOR-VPS")}),
    )
    .await;
    w.post_first_message("work").await;
    let claimed = w.claim(&mac).await;
    assert_eq!(claimed.status, StatusCode::OK, "{:?}", claimed.body);
    let run = claimed.body["run"]["id"].as_str().unwrap().to_owned();
    let mine = w
        .call(Method::GET, &format!("/v1/runs/{run}/secrets"), &mac, None)
        .await;
    assert_eq!(mine.status, StatusCode::OK, "{:?}", mine.body);
    let text = mine.body.to_string();
    assert!(text.contains("CIPHER-FOR-MAC"));
    assert!(
        !text.contains("CIPHER-FOR-VPS") && !text.contains("ONLY-FOR-VPS"),
        "{text}"
    );
    // ONLY_VPS exists but was not encrypted to mac: listed with no ciphertext, so mac can name it.
    let secrets = mine.body["secrets"].as_array().unwrap();
    let only = secrets
        .iter()
        .find(|s| s["name"] == "ONLY_VPS")
        .expect("listed");
    assert_eq!(only["ciphertext"], Value::Null);
    // Another runtime does not hold the run.
    let theirs = w
        .call(Method::GET, &format!("/v1/runs/{run}/secrets"), &vps, None)
        .await;
    assert_eq!(theirs.status, StatusCode::CONFLICT);
    assert!(!theirs.body.to_string().contains("CIPHER"));
    // A user cannot read them either.
    let user = w
        .call(
            Method::GET,
            &format!("/v1/runs/{run}/secrets"),
            &w.user,
            None,
        )
        .await;
    assert_eq!(user.status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_runtime_gives_its_public_key_and_clients_read_it_in_the_list() {
    let w = world().await;
    let (mac, _) = w.register("mac").await;
    let none = w.call(Method::GET, "/v1/runtimes", &w.user, None).await;
    assert!(none.body["runtimes"][0].get("public_key").is_none());
    let bad = w
        .call(
            Method::PUT,
            "/v1/runtime/key",
            &mac,
            Some(json!({"public_key": "not-a-key"})),
        )
        .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    let set = w
        .call(
            Method::PUT,
            "/v1/runtime/key",
            &mac,
            Some(json!({"public_key": KEY_A})),
        )
        .await;
    assert_eq!(set.status, StatusCode::NO_CONTENT, "{:?}", set.body);
    let listed = w.call(Method::GET, "/v1/runtimes", &w.user, None).await;
    assert_eq!(listed.body["runtimes"][0]["public_key"], KEY_A);
    // Registering with a key stores it from the start.
    let registration = w.registration_token().await;
    let registered = w
        .call(
            Method::POST,
            "/v1/runtimes/register",
            &registration,
            Some(json!({"name": "vps", "providers": ["claude-code"], "capacity": 1, "public_key": KEY_A})),
        )
        .await;
    assert_eq!(
        registered.status,
        StatusCode::CREATED,
        "{:?}",
        registered.body
    );
    let listed = w.call(Method::GET, "/v1/runtimes", &w.admin, None).await;
    let keys: Vec<&str> = listed.body["runtimes"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|r| r["public_key"].as_str())
        .collect();
    assert_eq!(keys.len(), 2);
}

#[tokio::test]
async fn the_audit_records_who_wrote_a_secret_and_never_its_value() {
    let w = world().await;
    w.register("mac").await;
    put(
        &w,
        &w.admin,
        "/v1/secrets/project:fogon/API_KEY",
        json!({"mac": armored("SECRET-LOOKING-CIPHERTEXT")}),
    )
    .await;
    let entries = w.audit_log.entries();
    let entry = entries
        .iter()
        .find(|e| e.action == "secret.put")
        .expect("recorded");
    assert_eq!(entry.subject, "project:fogon/API_KEY");
    assert!(!format!("{entries:?}").contains("SECRET-LOOKING"));
}

#[tokio::test]
async fn deleting_an_agent_forgets_its_secrets() {
    let w = world().await;
    w.register("mac").await;
    let made = w
        .call(
            Method::POST,
            "/v1/agents",
            &w.admin,
            Some(json!({"name": "helper"})),
        )
        .await;
    assert_eq!(made.status, StatusCode::CREATED);
    let stored = put(
        &w,
        &w.admin,
        "/v1/secrets/agent:helper/TOKEN",
        json!({"mac": armored("X")}),
    )
    .await;
    assert_eq!(stored.status, StatusCode::OK, "{:?}", stored.body);
    let gone = w
        .call(Method::DELETE, "/v1/agents/helper", &w.admin, None)
        .await;
    assert_eq!(gone.status, StatusCode::NO_CONTENT);
    let listed = w.call(Method::GET, "/v1/secrets", &w.admin, None).await;
    assert_eq!(listed.body["secrets"], json!([]));
}
