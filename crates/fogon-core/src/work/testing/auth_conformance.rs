//! The conformance suite of [`AuthStore`]: the same cases against the in-memory double and the
//! SQL adapters. Call [`run_all`] with a function that makes a fresh, empty store.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // assertions of a test suite

use std::future::Future;

use crate::work::application::{AuthStore, RuntimeRecord, TokenKind, TokenRecord, WorkError};
use crate::work::domain::WorkspaceName;

const NOW: i64 = 1_000_000;

/// Runs every case, each on a fresh store from `make`.
pub async fn run_all<S, F, Fut>(make: F)
where
    S: AuthStore,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    tokens_round_trip_and_hashes_are_unique(&make().await).await;
    a_registration_token_is_consumed_once(&make().await).await;
    revocation_is_recorded_once(&make().await).await;
    runtimes_have_unique_names_until_they_leave(&make().await).await;
    a_taken_name_does_not_spend_the_registration_token(&make().await).await;
    tokens_and_runtimes_keep_their_workspace(&make().await).await;
    the_default_workspace_exists_and_an_unknown_one_does_not(&make().await).await;
}

fn alpha() -> WorkspaceName {
    WorkspaceName::new("alpha").expect("workspace name")
}

fn token(id: &str, kind: TokenKind, hash: &str) -> TokenRecord {
    TokenRecord {
        id: id.to_owned(),
        kind,
        label: format!("label {id}"),
        hash: hash.to_owned(),
        runtime: None,
        workspace: (kind != TokenKind::Operator).then(WorkspaceName::default),
        created_at: NOW,
        expires_at: None,
        used_at: None,
        revoked_at: None,
    }
}

fn runtime(id: &str, name: &str) -> RuntimeRecord {
    RuntimeRecord {
        id: id.to_owned(),
        name: name.to_owned(),
        labels: vec!["gpu".to_owned(), "mac".to_owned()],
        providers: vec!["claude-code".to_owned()],
        launchers: vec!["host".to_owned(), "docker".to_owned()],
        capacity: 3,
        workspace: WorkspaceName::default(),
        public_key: None,
        registered_at: NOW,
        last_seen_at: NOW,
        deregistered_at: None,
    }
}

async fn tokens_round_trip_and_hashes_are_unique(store: &impl AuthStore) {
    let mut full = token("t1", TokenKind::Registration, "h1");
    full.expires_at = Some(NOW + 5);
    full.runtime = Some("rt-1".to_owned());
    store.insert_token(&full).await.expect("insert");
    assert_eq!(store.token("t1").await.expect("get"), Some(full.clone()));
    assert_eq!(
        store.token_by_hash("h1").await.expect("by hash"),
        Some(full)
    );
    assert_eq!(store.token_by_hash("nope").await.expect("by hash"), None);
    let same_hash = store
        .insert_token(&token("t2", TokenKind::User, "h1"))
        .await;
    assert!(matches!(same_hash, Err(WorkError::Conflict(_))));
    let same_id = store
        .insert_token(&token("t1", TokenKind::User, "h9"))
        .await;
    assert!(matches!(same_id, Err(WorkError::Conflict(_))));
    for kind in [TokenKind::Admin, TokenKind::User, TokenKind::Runtime] {
        let id = format!("k-{}", kind.as_str());
        store
            .insert_token(&token(&id, kind, &format!("hk-{id}")))
            .await
            .expect("kinds");
        assert_eq!(store.token(&id).await.unwrap().unwrap().kind, kind);
    }
}

async fn a_registration_token_is_consumed_once(store: &impl AuthStore) {
    let mut reg = token("r1", TokenKind::Registration, "hr1");
    reg.expires_at = Some(NOW + 1000);
    store.insert_token(&reg).await.expect("insert");
    assert!(
        !store.consume_registration("r1", NOW + 1000).await.unwrap(),
        "expired"
    );
    assert!(store.consume_registration("r1", NOW + 1).await.unwrap());
    assert!(
        !store.consume_registration("r1", NOW + 2).await.unwrap(),
        "single use"
    );
    assert_eq!(
        store.token("r1").await.unwrap().unwrap().used_at,
        Some(NOW + 1)
    );
    assert!(!store.consume_registration("ghost", NOW).await.unwrap());
}

async fn revocation_is_recorded_once(store: &impl AuthStore) {
    let mut own = token("u1", TokenKind::Runtime, "hu1");
    own.runtime = Some("rt-1".to_owned());
    let other = token("u2", TokenKind::User, "hu2");
    store.insert_token(&own).await.unwrap();
    store.insert_token(&other).await.unwrap();
    assert!(store.revoke_token("u2", NOW + 1).await.unwrap());
    assert!(!store.revoke_token("u2", NOW + 2).await.unwrap());
    assert!(!store.revoke_token("ghost", NOW).await.unwrap());
    assert_eq!(
        store.token("u2").await.unwrap().unwrap().revoked_at,
        Some(NOW + 1)
    );
    store.revoke_runtime_tokens("rt-1", NOW + 3).await.unwrap();
    assert_eq!(
        store.token("u1").await.unwrap().unwrap().revoked_at,
        Some(NOW + 3)
    );
}

async fn runtimes_have_unique_names_until_they_leave(store: &impl AuthStore) {
    let first = runtime("rt-1", "mac-mini");
    store.insert_runtime(&first).await.expect("insert");
    assert_eq!(store.runtime("rt-1").await.unwrap(), Some(first));
    let same_name = store.insert_runtime(&runtime("rt-2", "mac-mini")).await;
    assert!(matches!(same_name, Err(WorkError::Conflict(_))));
    store
        .insert_runtime(&runtime("rt-3", "alpha"))
        .await
        .unwrap();
    let names: Vec<String> = store
        .runtimes()
        .await
        .unwrap()
        .into_iter()
        .map(|r| r.name)
        .collect();
    assert_eq!(names, ["alpha", "mac-mini"]);
    store.touch_runtime("rt-1", NOW + 9).await.unwrap();
    assert_eq!(
        store.runtime("rt-1").await.unwrap().unwrap().last_seen_at,
        NOW + 9
    );
    assert!(store.deregister_runtime("rt-1", NOW + 10).await.unwrap());
    assert!(!store.deregister_runtime("rt-1", NOW + 11).await.unwrap());
    assert!(!store.deregister_runtime("ghost", NOW).await.unwrap());
    let left = store.runtime("rt-1").await.unwrap().unwrap();
    assert_eq!(left.deregistered_at, Some(NOW + 10));
    assert_eq!(store.runtimes().await.unwrap().len(), 1);
    store
        .insert_runtime(&runtime("rt-4", "mac-mini"))
        .await
        .expect("the name is free again");
}

async fn a_taken_name_does_not_spend_the_registration_token(store: &impl AuthStore) {
    for id in ["r1", "r2"] {
        store
            .insert_token(&token(id, TokenKind::Registration, &format!("h{id}")))
            .await
            .unwrap();
    }
    assert!(
        store
            .register_runtime("r1", &runtime("rt-1", "mac"), NOW + 1)
            .await
            .unwrap()
    );
    assert_eq!(
        store.token("r1").await.unwrap().unwrap().used_at,
        Some(NOW + 1)
    );
    let taken = store
        .register_runtime("r2", &runtime("rt-2", "mac"), NOW + 2)
        .await;
    assert!(matches!(taken, Err(WorkError::Conflict(_))));
    assert_eq!(
        store.token("r2").await.unwrap().unwrap().used_at,
        None,
        "the token that lost the name is still unspent"
    );
    assert!(
        store
            .register_runtime("r2", &runtime("rt-2", "other"), NOW + 3)
            .await
            .unwrap()
    );
    assert!(
        !store
            .register_runtime("r2", &runtime("rt-3", "third"), NOW + 4)
            .await
            .unwrap(),
        "a spent token registers nothing"
    );
    assert_eq!(store.runtime("rt-3").await.unwrap(), None);
}

async fn tokens_and_runtimes_keep_their_workspace(store: &impl AuthStore) {
    // An operator token has none; every other kind has one, `default` or another.
    let operator = token("op", TokenKind::Operator, "hop");
    assert_eq!(operator.workspace, None);
    store.insert_token(&operator).await.expect("operator");
    assert_eq!(store.token("op").await.unwrap(), Some(operator.clone()));
    assert_eq!(store.token_by_hash("hop").await.unwrap(), Some(operator));
    let mut admin = token("ad", TokenKind::Admin, "had");
    admin.workspace = Some(alpha());
    store.insert_token(&admin).await.expect("admin");
    assert_eq!(
        store.token("ad").await.unwrap().unwrap().workspace,
        Some(alpha())
    );
    let default = token("df", TokenKind::User, "hdf");
    store.insert_token(&default).await.expect("default");
    assert_eq!(
        store.token("df").await.unwrap().unwrap().workspace,
        Some(WorkspaceName::default())
    );
    // A runtime registered with a registration token of `alpha` is stored in `alpha`.
    let mut reg = token("rg", TokenKind::Registration, "hrg");
    reg.workspace = Some(alpha());
    store.insert_token(&reg).await.expect("registration");
    let mut member = runtime("rt-a", "in-alpha");
    member.workspace = alpha();
    assert!(
        store
            .register_runtime("rg", &member, NOW + 1)
            .await
            .unwrap()
    );
    assert_eq!(store.runtime("rt-a").await.unwrap(), Some(member.clone()));
    store
        .insert_runtime(&runtime("rt-d", "in-default"))
        .await
        .unwrap();
    let listed: Vec<(String, String)> = store
        .runtimes()
        .await
        .unwrap()
        .into_iter()
        .map(|r| (r.name, r.workspace.to_string()))
        .collect();
    assert_eq!(
        listed,
        [
            ("in-alpha".to_owned(), "alpha".to_owned()),
            ("in-default".to_owned(), "default".to_owned())
        ]
    );
}

async fn the_default_workspace_exists_and_an_unknown_one_does_not(store: &impl AuthStore) {
    assert!(
        store
            .workspace_exists(&WorkspaceName::default())
            .await
            .unwrap()
    );
    assert!(!store.workspace_exists(&alpha()).await.unwrap());
}
