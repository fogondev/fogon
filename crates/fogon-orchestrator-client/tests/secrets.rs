//! End-to-end encrypted secrets over the real router and the real SQLite store (S6, D143): the
//! client encrypts to the runtimes' public keys, the orchestrator keeps ciphertext only, each
//! runtime reads and opens its own, and no plaintext reaches the database file or its journal.
#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    clippy::too_many_lines
)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fogon_core::work::application::{
    AuditLog, AuthService, Completion, ControlPlane, EmptyPromptSource, Ports, PostMessage,
    SecretService, TokenKind, WorkError,
};
use fogon_core::work::domain::{
    AgentProfile, ClaimRequest, DomainError, KeyPrefix, Origin, Project, RunId, SecretName,
    SecretScope,
};
use fogon_core::work::runtime::RuntimeLink;
use fogon_core::work::testing::{FixedClock, SequentialIds, StaticAgentTemplates};
use fogon_orchestrator_client::{
    RuntimeClient, RuntimeIdentity, RuntimeSpec, Timeouts, UserClient,
};
use fogon_orchestrator_http::{EventHub, OrchestratorApi, Sha256Tokens, TokioWaker};
use fogon_sqlite::SqliteWorkStore;

const VALUE: &str = "hunter2-plaintext-value";

struct Server {
    url: String,
    admin: String,
    user: String,
    db: PathBuf,
    _dir: tempfile::TempDir,
}

async fn serve() -> Server {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("state.db");
    let store = Arc::new(SqliteWorkStore::open(&db).await.unwrap());
    let clock = Arc::new(FixedClock::new(1_000_000));
    let hub = Arc::new(EventHub::with_epoch("0badcafe"));
    let waker = Arc::new(TokioWaker::default());
    let ids = Arc::new(SequentialIds::default());
    let plane = ControlPlane::new(Ports {
        store: store.clone(),
        clock: clock.clone(),
        ids: ids.clone(),
        bus: hub.clone(),
        waker: waker.clone(),
        prompts: Arc::new(EmptyPromptSource),
    })
    .with_templates(Arc::new(StaticAgentTemplates::generic()));
    let auth = AuthService::new(store.clone(), Arc::new(Sha256Tokens), clock.clone(), ids);
    let admin = auth
        .issue(TokenKind::Admin, "root", None)
        .await
        .unwrap()
        .secret;
    let user = auth
        .issue(TokenKind::User, "app", None)
        .await
        .unwrap()
        .secret;
    plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").unwrap(),
            AgentProfile::new("claude-code"),
        ))
        .await
        .unwrap();
    let audit: Arc<dyn AuditLog> = store.clone();
    let secrets = SecretService::new(store.clone(), store.clone(), store, clock);
    let router = OrchestratorApi::new(plane, auth, waker, hub)
        .with_audit_log(audit)
        .with_secrets(secrets)
        .with_long_poll_ms(200)
        .router();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    });
    Server {
        url,
        admin,
        user,
        db,
        _dir: dir,
    }
}

/// Registers a runtime with a fresh identity (or none) and returns its link and identity.
async fn runtime(s: &Server, name: &str, keyed: bool) -> (RuntimeClient, Option<RuntimeIdentity>) {
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let registration = admin.create_registration_token("boot", None).await.unwrap();
    let identity = keyed.then(RuntimeIdentity::generate);
    let spec = RuntimeSpec {
        name: name.to_owned(),
        labels: vec![],
        providers: vec!["claude-code".to_owned()],
        launchers: vec!["host".to_owned()],
        capacity: 1,
        public_key: identity.as_ref().map(RuntimeIdentity::recipient),
    };
    let (client, _) =
        RuntimeClient::register(&s.url, &registration.token, &spec, Timeouts::default())
            .await
            .unwrap();
    (client, identity)
}

fn claim(runtime: &str) -> ClaimRequest {
    ClaimRequest {
        runtime: runtime.to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }
}

async fn run_for(s: &Server, link: &RuntimeClient, runtime: &str) -> RunId {
    let user = UserClient::new(&s.url, &s.user).unwrap();
    user.post_message(&PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "work".to_owned(),
        submission_id: None,
        origin: Origin::Api,
    })
    .await
    .unwrap();
    link.claim(&claim(runtime))
        .await
        .unwrap()
        .expect("a task")
        .run
        .id
}

fn project() -> SecretScope {
    SecretScope::Project("fogon".to_owned())
}

fn api_key() -> SecretName {
    SecretName::new("API_KEY").unwrap()
}

/// Every byte the database keeps: the file and its journal.
fn database_bytes(db: &Path) -> Vec<u8> {
    let mut all = Vec::new();
    for suffix in ["", "-wal", "-shm"] {
        let mut name = db.as_os_str().to_owned();
        name.push(suffix);
        if let Ok(bytes) = std::fs::read(PathBuf::from(name)) {
            all.extend(bytes);
        }
    }
    all
}

fn contains(haystack: &[u8], needle: &str) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle.as_bytes())
}

#[tokio::test]
async fn a_secret_set_by_the_client_never_reaches_the_orchestrator_in_plaintext() {
    let s = serve().await;
    let (mac, mac_key) = runtime(&s, "mac", true).await;
    let (_vps, _) = runtime(&s, "vps", true).await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    let stored = admin
        .set_secret(&project(), &api_key(), VALUE, None)
        .await
        .unwrap();
    assert_eq!(
        stored.runtimes,
        ["mac", "vps"],
        "every runtime that has a key, by default"
    );
    let listed = admin.secrets().await.unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!format!("{listed:?}").contains(VALUE));

    let bytes = database_bytes(&s.db);
    assert!(
        contains(&bytes, "BEGIN AGE ENCRYPTED FILE"),
        "the ciphertext is what the database keeps"
    );
    assert!(!contains(&bytes, VALUE), "the database holds no plaintext");
    assert!(!contains(&bytes, "hunter2"), "nor a piece of it");

    // The audit trail of that very database says who wrote it, and not what.
    let audit = admin.audit(None).await.unwrap();
    let entry = audit
        .iter()
        .find(|e| e.action == "secret.put")
        .expect("audited");
    assert_eq!(entry.subject, "project:fogon/API_KEY");

    // The runtime reads its own ciphertext and opens it with its own key.
    let run = run_for(&s, &mac, "mac").await;
    let mine = mac.secrets(&run).await.unwrap();
    assert_eq!(mine.len(), 1);
    let ciphertext = mine[0].ciphertext.clone().expect("its own ciphertext");
    assert_eq!(mac_key.unwrap().decrypt(&ciphertext).unwrap(), VALUE);
}

#[tokio::test]
async fn a_runtime_the_secret_was_not_encrypted_to_cannot_open_anything_and_is_told_so() {
    let s = serve().await;
    let (mac, mac_key) = runtime(&s, "mac", true).await;
    let (third, third_key) = runtime(&s, "third", true).await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    admin
        .set_secret(&project(), &api_key(), VALUE, Some(&["mac".to_owned()]))
        .await
        .unwrap();
    let run = run_for(&s, &mac, "mac").await;
    let ciphertext = mac.secrets(&run).await.unwrap()[0]
        .ciphertext
        .clone()
        .unwrap();
    // The third runtime has the other's ciphertext in hand and still cannot open it.
    assert!(third_key.unwrap().decrypt(&ciphertext).is_err());
    assert!(mac_key.unwrap().decrypt(&ciphertext).is_ok());
    // The project runs one at a time: let the first run end before the next is claimed.
    mac.start(&run).await.unwrap();
    mac.complete(&run, Completion::succeeded()).await.unwrap();
    // Asked about its own run, the secret exists for it with no ciphertext: the run fails by name.
    let run = run_for(&s, &third, "third").await;
    let theirs = third.secrets(&run).await.unwrap();
    assert_eq!(theirs.len(), 1);
    assert_eq!(theirs[0].name.as_str(), "API_KEY");
    assert_eq!(theirs[0].ciphertext, None);
}

#[tokio::test]
async fn setting_a_secret_names_what_is_wrong_and_never_the_value() {
    let s = serve().await;
    let (_keyed, _) = runtime(&s, "mac", true).await;
    let (_bare, _) = runtime(&s, "bare", false).await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    // A runtime without a key cannot be chosen: the message says which.
    let keyless = admin
        .set_secret(&project(), &api_key(), VALUE, Some(&["bare".to_owned()]))
        .await
        .unwrap_err();
    assert!(keyless.to_string().contains("bare"), "{keyless}");
    assert!(!keyless.to_string().contains(VALUE));
    let missing = admin
        .set_secret(&project(), &api_key(), VALUE, Some(&["ghost".to_owned()]))
        .await
        .unwrap_err();
    assert!(missing.to_string().contains("ghost"), "{missing}");
    // The default skips the one without a key.
    let stored = admin
        .set_secret(&project(), &api_key(), VALUE, None)
        .await
        .unwrap();
    assert_eq!(stored.runtimes, ["mac"]);
    // A scope that does not exist is not found, and nothing about the value is in the answer.
    let nobody = SecretScope::Agent(fogon_core::work::domain::AgentName::new("nobody").unwrap());
    let gone = admin
        .set_secret(&nobody, &api_key(), VALUE, None)
        .await
        .unwrap_err();
    assert!(matches!(gone, WorkError::NotFound { .. }), "{gone:?}");
    assert!(!format!("{gone:?}").contains(VALUE));
    // No runtime has a key at all.
    let alone = serve().await;
    let (_bare, _) = runtime(&alone, "bare", false).await;
    let admin = UserClient::new(&alone.url, &alone.admin).unwrap();
    let none = admin
        .set_secret(&project(), &api_key(), VALUE, None)
        .await
        .unwrap_err();
    assert!(
        matches!(none, WorkError::Domain(DomainError::Invalid(_))),
        "{none:?}"
    );
    assert!(!contains(&database_bytes(&alone.db), VALUE));
}

#[tokio::test]
async fn deleting_a_secret_removes_every_ciphertext_and_a_member_cannot_manage_them() {
    let s = serve().await;
    let (_mac, _) = runtime(&s, "mac", true).await;
    let admin = UserClient::new(&s.url, &s.admin).unwrap();
    admin
        .set_secret(&project(), &api_key(), VALUE, None)
        .await
        .unwrap();
    let member = UserClient::new(&s.url, &s.user).unwrap();
    assert!(
        member.secrets().await.is_err(),
        "a member cannot even list them"
    );
    assert!(
        member
            .set_secret(&project(), &api_key(), VALUE, None)
            .await
            .is_err()
    );
    admin.delete_secret(&project(), &api_key()).await.unwrap();
    assert_eq!(admin.secrets().await.unwrap().len(), 0);
    assert!(matches!(
        admin.delete_secret(&project(), &api_key()).await,
        Err(WorkError::NotFound { .. })
    ));
}
