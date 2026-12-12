//! The conformance suite of [`SecretStore`]: the same cases against the in-memory double and the
//! SQL adapters. Call [`run_all`] with a function that makes a fresh, empty store.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // assertions of a test suite

use std::collections::BTreeMap;
use std::future::Future;

use crate::work::application::SecretStore;
use crate::work::domain::{AgentName, SecretName, SecretScope, WorkspaceName};

const NOW: i64 = 1_000_000;

/// Runs every case, each on a fresh store from `make`.
pub async fn run_all<S, F, Fut>(make: F)
where
    S: SecretStore,
    F: Fn() -> Fut,
    Fut: Future<Output = S>,
{
    a_secret_keeps_one_ciphertext_per_runtime_and_the_list_shows_none(&make().await).await;
    a_write_replaces_the_ciphertexts_and_keeps_the_creation_time(&make().await).await;
    a_runtime_gets_only_its_own_ciphertext(&make().await).await;
    workspaces_never_see_each_others_secrets(&make().await).await;
    delete_removes_one_secret_or_a_whole_scope(&make().await).await;
}

fn ws(name: &str) -> WorkspaceName {
    WorkspaceName::new(name).expect("workspace name")
}

fn agent(name: &str) -> SecretScope {
    SecretScope::Agent(AgentName::new(name).expect("agent name"))
}

fn project(name: &str) -> SecretScope {
    SecretScope::Project(name.to_owned())
}

fn name(text: &str) -> SecretName {
    SecretName::new(text).expect("secret name")
}

fn cipher(runtimes: &[(&str, &str)]) -> BTreeMap<String, String> {
    runtimes
        .iter()
        .map(|(runtime, text)| {
            (
                (*runtime).to_owned(),
                format!(
                    "-----BEGIN AGE ENCRYPTED FILE-----\n{text}\n-----END AGE ENCRYPTED FILE-----\n"
                ),
            )
        })
        .collect()
}

async fn a_secret_keeps_one_ciphertext_per_runtime_and_the_list_shows_none(
    store: &impl SecretStore,
) {
    let default = WorkspaceName::default();
    let made = store
        .put_secret(
            &default,
            &project("fogon"),
            &name("API_KEY"),
            &cipher(&[("mac", "AAA"), ("vps", "BBB")]),
            NOW,
        )
        .await
        .expect("put");
    assert_eq!(made.runtimes, ["mac", "vps"]);
    store
        .put_secret(
            &default,
            &agent("dev"),
            &name("TOKEN"),
            &cipher(&[("mac", "CCC")]),
            NOW,
        )
        .await
        .expect("put");
    let listed = store.secrets(&default).await.expect("list");
    // Sorted by scope, then name: agents before projects.
    let shown: Vec<(String, String, Vec<String>)> = listed
        .iter()
        .map(|s| (s.scope.to_string(), s.name.to_string(), s.runtimes.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "agent:dev".to_owned(),
                "TOKEN".to_owned(),
                vec!["mac".to_owned()]
            ),
            (
                "project:fogon".to_owned(),
                "API_KEY".to_owned(),
                vec!["mac".to_owned(), "vps".to_owned()]
            ),
        ]
    );
    // A summary has no ciphertext at all: not in its fields, not in its print.
    let printed = format!("{listed:?}");
    assert!(
        !printed.contains("AAA") && !printed.contains("BEGIN AGE"),
        "{printed}"
    );
}

async fn a_write_replaces_the_ciphertexts_and_keeps_the_creation_time(store: &impl SecretStore) {
    let default = WorkspaceName::default();
    let scope = project("fogon");
    let key = name("API_KEY");
    store
        .put_secret(
            &default,
            &scope,
            &key,
            &cipher(&[("mac", "AAA"), ("vps", "BBB")]),
            NOW,
        )
        .await
        .expect("first");
    let second = store
        .put_secret(&default, &scope, &key, &cipher(&[("vps", "DDD")]), NOW + 10)
        .await
        .expect("second");
    assert_eq!(
        second.runtimes,
        ["vps"],
        "a runtime left out no longer holds it"
    );
    assert_eq!((second.created_at, second.updated_at), (NOW, NOW + 10));
    let mac = store
        .secrets_for(&default, std::slice::from_ref(&scope), "mac")
        .await
        .expect("for mac");
    assert_eq!(mac.len(), 1);
    assert_eq!(mac[0].ciphertext, None);
}

async fn a_runtime_gets_only_its_own_ciphertext(store: &impl SecretStore) {
    let default = WorkspaceName::default();
    store
        .put_secret(
            &default,
            &project("fogon"),
            &name("API_KEY"),
            &cipher(&[("mac", "AAA"), ("vps", "BBB")]),
            NOW,
        )
        .await
        .expect("put");
    store
        .put_secret(
            &default,
            &agent("dev"),
            &name("TOKEN"),
            &cipher(&[("vps", "CCC")]),
            NOW,
        )
        .await
        .expect("put");
    store
        .put_secret(
            &default,
            &project("other"),
            &name("NOT_MINE"),
            &cipher(&[("mac", "EEE")]),
            NOW,
        )
        .await
        .expect("put");
    let scopes = [project("fogon"), agent("dev")];
    let for_mac = store
        .secrets_for(&default, &scopes, "mac")
        .await
        .expect("mac");
    let seen: Vec<(String, Option<bool>)> = for_mac
        .iter()
        .map(|s| {
            (
                s.name.to_string(),
                s.ciphertext.as_ref().map(|c| c.contains("AAA")),
            )
        })
        .collect();
    // Only the scopes asked for; the agent's TOKEN exists but has nothing for `mac`.
    assert_eq!(
        seen,
        [
            ("TOKEN".to_owned(), None),
            ("API_KEY".to_owned(), Some(true))
        ]
    );
    let for_vps = store
        .secrets_for(&default, &scopes, "vps")
        .await
        .expect("vps");
    let dump = format!("{for_vps:?}");
    assert!(!dump.contains("AAA"), "vps never gets mac's ciphertext");
    assert_eq!(
        for_vps
            .iter()
            .filter_map(|s| s.ciphertext.as_deref())
            .filter(|c| c.contains("BBB") || c.contains("CCC"))
            .count(),
        2
    );
    let for_nobody = store
        .secrets_for(&default, &scopes, "ghost")
        .await
        .expect("ghost");
    assert!(for_nobody.iter().all(|s| s.ciphertext.is_none()));
}

async fn workspaces_never_see_each_others_secrets(store: &impl SecretStore) {
    let default = WorkspaceName::default();
    let acme = ws("acme");
    let scope = project("fogon");
    store
        .put_secret(
            &default,
            &scope,
            &name("API_KEY"),
            &cipher(&[("mac", "AAA")]),
            NOW,
        )
        .await
        .expect("default");
    store
        .put_secret(
            &acme,
            &scope,
            &name("API_KEY"),
            &cipher(&[("mac", "ZZZ")]),
            NOW,
        )
        .await
        .expect("acme");
    let acme_list = store.secrets(&acme).await.expect("acme list");
    assert_eq!(acme_list.len(), 1);
    let for_acme = store
        .secrets_for(&acme, std::slice::from_ref(&scope), "mac")
        .await
        .expect("for acme");
    assert!(for_acme[0].ciphertext.as_deref().unwrap().contains("ZZZ"));
    let other = store.secrets(&ws("other")).await.expect("other list");
    assert_eq!(other.len(), 0);
    assert!(
        store
            .delete_secret(&ws("other"), &scope, &name("API_KEY"))
            .await
            .expect("delete elsewhere")
            .eq(&false),
        "a workspace cannot delete another's secret"
    );
    assert_eq!(store.secrets(&default).await.expect("still").len(), 1);
}

async fn delete_removes_one_secret_or_a_whole_scope(store: &impl SecretStore) {
    let default = WorkspaceName::default();
    for secret in ["ONE", "TWO"] {
        store
            .put_secret(
                &default,
                &agent("dev"),
                &name(secret),
                &cipher(&[("mac", "AAA")]),
                NOW,
            )
            .await
            .expect("put");
    }
    store
        .put_secret(
            &default,
            &project("fogon"),
            &name("KEEP"),
            &cipher(&[("mac", "AAA")]),
            NOW,
        )
        .await
        .expect("put");
    assert!(
        store
            .delete_secret(&default, &agent("dev"), &name("ONE"))
            .await
            .expect("delete")
    );
    assert!(
        !store
            .delete_secret(&default, &agent("dev"), &name("ONE"))
            .await
            .expect("again")
    );
    store
        .delete_scope(&default, &agent("dev"))
        .await
        .expect("scope");
    let left: Vec<String> = store
        .secrets(&default)
        .await
        .expect("list")
        .iter()
        .map(|s| s.name.to_string())
        .collect();
    assert_eq!(left, ["KEEP"]);
}
