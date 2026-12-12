//! The secret use cases (S6): what may be stored, for whom, and what a run's runtime gets.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, InMemoryAuthStore, InMemorySecretStore, block_on};

const ARMOR: &str = "-----BEGIN AGE ENCRYPTED FILE-----";

struct Rig {
    harness: Harness,
    service: SecretService,
    secrets: Arc<InMemorySecretStore>,
}

fn runtime(name: &str, workspace: &WorkspaceName) -> RuntimeRecord {
    RuntimeRecord {
        id: format!("id-{name}"),
        name: name.to_owned(),
        labels: Vec::new(),
        providers: vec!["claude-code".to_owned()],
        launchers: vec!["host".to_owned()],
        capacity: 1,
        workspace: workspace.clone(),
        public_key: None,
        registered_at: 0,
        last_seen_at: 0,
        deregistered_at: None,
    }
}

fn rig() -> Rig {
    let harness = Harness::new();
    let auth = Arc::new(InMemoryAuthStore::default());
    for name in ["mac", "vps"] {
        block_on(auth.insert_runtime(&runtime(name, &WorkspaceName::default()))).expect("runtime");
    }
    let secrets = Arc::new(InMemorySecretStore::default());
    let service = SecretService::new(
        secrets.clone(),
        harness.store.clone(),
        auth,
        harness.clock.clone(),
    );
    Rig {
        harness,
        service,
        secrets,
    }
}

fn armored(body: &str) -> String {
    format!("{ARMOR}\n{body}\n-----END AGE ENCRYPTED FILE-----\n")
}

fn texts(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    pairs
        .iter()
        .map(|(runtime, body)| ((*runtime).to_owned(), armored(body)))
        .collect()
}

fn project() -> SecretScope {
    SecretScope::Project("fogon".to_owned())
}

fn name(text: &str) -> SecretName {
    SecretName::new(text).expect("secret name")
}

fn put(
    rig: &Rig,
    scope: &SecretScope,
    secret: &str,
    pairs: &[(&str, &str)],
) -> Result<(), WorkError> {
    block_on(rig.service.put(
        &WorkspaceName::default(),
        scope,
        &name(secret),
        &texts(pairs),
    ))
    .map(|_| ())
}

#[test]
fn only_age_ciphertext_is_stored_so_a_plaintext_value_is_refused_and_never_echoed() {
    let rig = rig();
    let mut plain = BTreeMap::new();
    plain.insert("mac".to_owned(), "hunter2-plaintext".to_owned());
    let refused = block_on(rig.service.put(
        &WorkspaceName::default(),
        &project(),
        &name("API_KEY"),
        &plain,
    ))
    .expect_err("a plaintext is refused");
    let text = refused.to_string();
    assert!(text.contains("not an age ciphertext"), "{text}");
    assert!(!text.contains("hunter2"), "{text}");
    assert!(!rig.secrets.dump().contains("hunter2"));
    assert!(
        put(&rig, &project(), "API_KEY", &[]).is_err(),
        "no recipient"
    );
}

#[test]
fn a_secret_names_runtimes_of_its_workspace_and_a_scope_that_exists() {
    let rig = rig();
    let unknown = put(&rig, &project(), "API_KEY", &[("ghost", "x")]).expect_err("no such runtime");
    assert!(unknown.to_string().contains("ghost"));
    let scope = SecretScope::Agent(AgentName::new("nobody").expect("name"));
    assert!(matches!(
        put(&rig, &scope, "API_KEY", &[("mac", "x")]),
        Err(WorkError::NotFound { kind: "agent", .. })
    ));
    let elsewhere = SecretScope::Project("not-a-project".to_owned());
    assert!(matches!(
        put(&rig, &elsewhere, "API_KEY", &[("mac", "x")]),
        Err(WorkError::NotFound {
            kind: "project",
            ..
        })
    ));
    // The project belongs to `default`: another workspace cannot put secrets on it.
    let acme = WorkspaceName::new("acme").expect("name");
    let from_acme =
        block_on(
            rig.service
                .put(&acme, &project(), &name("API_KEY"), &texts(&[("mac", "x")])),
        );
    assert!(matches!(
        from_acme,
        Err(WorkError::NotFound {
            kind: "project",
            ..
        })
    ));
    put(&rig, &project(), "API_KEY", &[("mac", "x"), ("vps", "y")]).expect("a valid put");
}

#[test]
fn a_secret_name_is_an_environment_variable_and_never_one_of_fogons() {
    for good in ["API_KEY", "_x", "a1"] {
        SecretName::new(good).expect(good);
    }
    for bad in [
        "",
        "1A",
        "has space",
        "A-B",
        "FOGON_TOKEN",
        "fogon_run_id",
        &"A".repeat(65),
    ] {
        assert!(SecretName::new(bad).is_err(), "{bad:?}");
    }
    assert_eq!(
        SecretScope::parse("agent:dev").expect("scope").to_string(),
        "agent:dev"
    );
    assert!(SecretScope::parse("team:dev").is_err());
    assert!(SecretScope::parse("agent:Bad Name").is_err());
}

#[test]
fn the_list_has_names_and_runtimes_and_a_delete_of_nothing_is_not_found() {
    let rig = rig();
    put(&rig, &project(), "API_KEY", &[("mac", "x"), ("vps", "y")]).expect("put");
    let listed = block_on(rig.service.list(&WorkspaceName::default())).expect("list");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].runtimes, ["mac", "vps"]);
    block_on(
        rig.service
            .delete(&WorkspaceName::default(), &project(), &name("API_KEY")),
    )
    .expect("delete");
    assert!(matches!(
        block_on(
            rig.service
                .delete(&WorkspaceName::default(), &project(), &name("API_KEY"))
        ),
        Err(WorkError::NotFound { kind: "secret", .. })
    ));
}

#[test]
fn a_run_gets_the_secrets_of_its_agent_and_project_with_its_own_ciphertext_and_the_project_wins() {
    let rig = rig();
    let agent_name = block_on(rig.harness.plane.projects())
        .expect("projects")
        .remove(0)
        .default_agent
        .expect("default agent");
    let agent = SecretScope::Agent(agent_name.clone());
    put(&rig, &project(), "SHARED", &[("mac", "project-mac")]).expect("put");
    put(&rig, &agent, "SHARED", &[("mac", "agent-mac")]).expect("put");
    put(&rig, &agent, "ONLY_AGENT", &[("vps", "agent-vps")]).expect("put");
    let for_mac =
        block_on(
            rig.service
                .for_run(&WorkspaceName::default(), "mac", Some(&agent_name), "fogon"),
        )
        .expect("for mac");
    let shown: Vec<(String, String, bool)> = for_mac
        .iter()
        .map(|s| {
            (
                s.scope.to_string(),
                s.name.to_string(),
                s.ciphertext
                    .as_deref()
                    .is_some_and(|c| c.contains("project-mac")),
            )
        })
        .collect();
    assert_eq!(
        shown,
        [
            (
                "agent:fogon-agent".to_owned(),
                "ONLY_AGENT".to_owned(),
                false
            ),
            ("project:fogon".to_owned(), "SHARED".to_owned(), true)
        ]
    );
    assert_eq!(
        for_mac[0].ciphertext, None,
        "ONLY_AGENT has nothing for mac"
    );
}
