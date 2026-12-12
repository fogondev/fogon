//! The secrets the desktop manages (S6, D143, T3.3b): `GET|POST /v1/secrets` and `DELETE
//! /v1/secrets/{scope}/{name}` over a real orchestrator. The value goes to `fogond` once, is
//! encrypted there to the runtimes' keys and only ciphertext reaches the orchestrator; it is
//! never answered, logged nor kept.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)] // test code may panic

mod common;

use std::path::PathBuf;
use std::time::{Duration, Instant};

use common::{Daemon, Home};
use fogon_app::build_orchestrator_server;
use fogon_core::work::application::{Completion, PostMessage};
use fogon_core::work::domain::{ClaimRequest, Origin};
use fogon_core::work::runtime::RuntimeLink;
use fogon_orchestrator_client::{
    RuntimeClient, RuntimeIdentity, RuntimeSpec, Timeouts, UserClient,
};
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

const WITHIN: Duration = Duration::from_secs(20);
const VALUE: &str = "hunter2-plaintext-value";

struct Orchestrator {
    url: String,
    admin: String,
    db: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    _dir: tempfile::TempDir,
}

impl Orchestrator {
    async fn start() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("orchestrator.db");
        let server = build_orchestrator_server(&db, None).await.unwrap();
        let admin = server.bootstrap_admin("test").await.unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = oneshot::channel::<()>();
        tokio::spawn(async move {
            let _ = server
                .serve(listener, async {
                    let _ = stopped.await;
                })
                .await;
        });
        Self {
            url,
            admin,
            db,
            stop: Some(stop),
            _dir: dir,
        }
    }

    fn user(&self) -> UserClient {
        UserClient::new(&self.url, &self.admin).unwrap()
    }

    /// Registers a runtime; keyed ones get a fresh identity.
    async fn runtime(&self, name: &str, keyed: bool) -> (RuntimeClient, Option<RuntimeIdentity>) {
        let token = self
            .user()
            .create_registration_token("test", None)
            .await
            .unwrap();
        let identity = keyed.then(RuntimeIdentity::generate);
        let spec = RuntimeSpec {
            name: name.to_owned(),
            labels: Vec::new(),
            providers: vec!["claude-code".to_owned()],
            launchers: vec!["host".to_owned()],
            capacity: 1,
            public_key: identity.as_ref().map(RuntimeIdentity::recipient),
        };
        let client = RuntimeClient::register(&self.url, &token.token, &spec, Timeouts::default())
            .await
            .unwrap()
            .0;
        (client, identity)
    }

    /// The bytes the orchestrator's database keeps (file and journal).
    fn database_bytes(&self) -> Vec<u8> {
        let mut all = Vec::new();
        for suffix in ["", "-wal", "-shm"] {
            let mut name = self.db.as_os_str().to_owned();
            name.push(suffix);
            if let Ok(bytes) = std::fs::read(PathBuf::from(name)) {
                all.extend(bytes);
            }
        }
        all
    }
}

impl Drop for Orchestrator {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
    }
}

fn daemon(home: &Home, orchestrator: &Orchestrator) -> Daemon {
    let factory = common::FACTORY.replace(
        "mode: local\n  runtime:\n    launcher: host\n    max_concurrent: 1\n",
        &format!("mode: remote\n  url: {}\n", orchestrator.url),
    );
    std::fs::write(home.factory(), factory).unwrap();
    home.start_with_env(&[], &[("FOGON_ORCHESTRATOR_TOKEN", &orchestrator.admin)])
}

fn until_ok(daemon: &Daemon, path: &str) -> Value {
    let deadline = Instant::now() + WITHIN;
    loop {
        let reply = daemon.get(path, &[]);
        if reply.status == 200 {
            return reply.json();
        }
        assert!(
            Instant::now() < deadline,
            "{path}: {} {}",
            reply.status,
            reply.body
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A daemon over an orchestrator that already holds the factory's project `demo`.
async fn rig() -> (Home, Orchestrator, Daemon) {
    let orchestrator = Orchestrator::start().await;
    let home = Home::new();
    let daemon = daemon(&home, &orchestrator);
    until_ok(&daemon, "/v1/agent-templates");
    until_ok(&daemon, "/v1/chat/demo");
    (home, orchestrator, daemon)
}

fn strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item.as_str().unwrap().to_owned())
        .collect()
}

fn secret_in<'a>(list: &'a Value, name: &str) -> &'a Value {
    list["secrets"]
        .as_array()
        .unwrap()
        .iter()
        .find(|secret| secret["name"] == name)
        .unwrap_or_else(|| panic!("no secret {name} in {list}"))
}

/// What a runtime gets for a run of `demo`: its own armored ciphertext of each secret.
async fn ciphertexts_for(
    orchestrator: &Orchestrator,
    link: &RuntimeClient,
    runtime: &str,
) -> Vec<(String, Option<String>)> {
    orchestrator
        .user()
        .post_message(&PostMessage {
            project: "demo".to_owned(),
            ticket: None,
            text: "work".to_owned(),
            submission_id: None,
            origin: Origin::Api,
        })
        .await
        .unwrap();
    let claimed = link
        .claim(&ClaimRequest {
            runtime: runtime.to_owned(),
            free_slots: 1,
            providers: vec!["claude-code".to_owned()],
            labels: vec![],
            talk: false,
        })
        .await
        .unwrap()
        .expect("a task");
    let secrets = link.secrets(&claimed.run.id).await.unwrap();
    // One run of a project at a time: finish this one so the next runtime can claim.
    link.start(&claimed.run.id).await.unwrap();
    link.complete(&claimed.run.id, Completion::succeeded())
        .await
        .unwrap();
    secrets
        .into_iter()
        .map(|secret| (secret.name.to_string(), secret.ciphertext))
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_keyed_runtime_without_a_ciphertext_is_listed_as_pending() {
    let (_home, orchestrator, daemon) = rig().await;
    let _a = orchestrator.runtime("alpha", true).await;
    // `beta` registers after the secret was set, and `gamma` has no key at all.
    let user = orchestrator.user();
    user.set_secret(
        &fogon_core::work::domain::SecretScope::Project("demo".to_owned()),
        &fogon_core::work::domain::SecretName::new("API_KEY").unwrap(),
        VALUE,
        None,
    )
    .await
    .unwrap();
    let _b = orchestrator.runtime("beta", true).await;
    let _c = orchestrator.runtime("gamma", false).await;

    let list = until_ok(&daemon, "/v1/secrets");
    let secret = secret_in(&list, "API_KEY");
    assert_eq!(secret["scope"], "project:demo");
    assert_eq!(secret["kind"], "project");
    assert_eq!(secret["owner"], "demo");
    assert_eq!(strings(&secret["runtimes"]), ["alpha"]);
    assert_eq!(strings(&secret["pending"]), ["beta"], "gamma has no key");
    let runtimes: Vec<(String, bool)> = list["runtimes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| (r["name"].as_str().unwrap().to_owned(), r["has_key"] == true))
        .collect();
    assert!(runtimes.contains(&("beta".to_owned(), true)));
    assert!(runtimes.contains(&("gamma".to_owned(), false)));
    assert!(!list.to_string().contains(VALUE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setting_encrypts_to_every_keyed_runtime_and_only_ciphertext_reaches_the_orchestrator() {
    let (_home, orchestrator, daemon) = rig().await;
    let (alpha, alpha_key) = orchestrator.runtime("alpha", true).await;
    let (beta, beta_key) = orchestrator.runtime("beta", true).await;
    let _gamma = orchestrator.runtime("gamma", false).await;

    let reply = daemon.post(
        "/v1/secrets",
        &json!({"scope": "project:demo", "name": "API_KEY", "value": VALUE}),
        &[],
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    assert!(!reply.body.contains(VALUE), "the value is never echoed");
    let stored = reply.json();
    assert_eq!(strings(&stored["runtimes"]), ["alpha", "beta"]);
    assert_eq!(strings(&stored["pending"]), Vec::<String>::new());

    let bytes = orchestrator.database_bytes();
    assert!(
        bytes
            .windows(VALUE.len())
            .all(|window| window != VALUE.as_bytes()),
        "the database holds no plaintext"
    );

    // Each runtime opens its own ciphertext to the value; nobody else holds one.
    for (link, name, key) in [(&alpha, "alpha", alpha_key), (&beta, "beta", beta_key)] {
        let got = ciphertexts_for(&orchestrator, link, name).await;
        let (_, sealed) = got.iter().find(|(n, _)| n == "API_KEY").unwrap();
        let opened = key.unwrap().decrypt(sealed.as_deref().unwrap()).unwrap();
        assert_eq!(opened, VALUE);
    }

    // Nothing the daemon printed carries the value.
    let output = daemon.terminate();
    let all = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        common::stderr(&output)
    );
    assert!(!all.contains(VALUE), "the daemon logged the value");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn setting_for_chosen_runtimes_leaves_the_others_pending() {
    let (_home, orchestrator, daemon) = rig().await;
    let _a = orchestrator.runtime("alpha", true).await;
    let _b = orchestrator.runtime("beta", true).await;
    let reply = daemon.post(
        "/v1/secrets",
        &json!({"scope": "project:demo", "name": "TOKEN", "value": VALUE, "runtimes": ["beta"]}),
        &[],
    );
    assert_eq!(reply.status, 200, "{}", reply.body);
    let list = until_ok(&daemon, "/v1/secrets");
    let secret = secret_in(&list, "TOKEN");
    assert_eq!(strings(&secret["runtimes"]), ["beta"]);
    assert_eq!(strings(&secret["pending"]), ["alpha"]);

    // Setting it again for every keyed runtime clears the pending state.
    let again = daemon.post(
        "/v1/secrets",
        &json!({"scope": "project:demo", "name": "TOKEN", "value": VALUE}),
        &[],
    );
    assert_eq!(again.status, 200, "{}", again.body);
    assert_eq!(strings(&again.json()["pending"]), Vec::<String>::new());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bad_name_scope_or_value_is_refused_like_the_cli_without_echoing_the_value() {
    let (_home, orchestrator, daemon) = rig().await;
    let _a = orchestrator.runtime("alpha", true).await;
    let post = |body: Value| daemon.post("/v1/secrets", &body, &[]);

    let name = post(json!({"scope": "project:demo", "name": "FOGON_X", "value": VALUE}));
    assert_eq!(name.status, 400, "{}", name.body);
    let cli_name = fogon_core::work::domain::SecretName::new("FOGON_X")
        .unwrap_err()
        .to_string();
    assert_eq!(name.json()["error"]["message"], cli_name.as_str());

    let scope = post(json!({"scope": "team:demo", "name": "OK", "value": VALUE}));
    assert_eq!(scope.status, 400, "{}", scope.body);

    let multi = post(json!({"scope": "project:demo", "name": "OK", "value": "top\nsecret"}));
    assert_eq!(multi.status, 400, "{}", multi.body);
    assert!(multi.body.contains("a secret is a single line"));
    assert!(!multi.body.contains("top"));

    let empty = post(json!({"scope": "project:demo", "name": "OK", "value": ""}));
    assert_eq!(empty.status, 400, "{}", empty.body);

    let big = "x".repeat(fogon_orchestrator_client::MAX_SECRET_VALUE_BYTES + 1);
    let large = post(json!({"scope": "project:demo", "name": "OK", "value": big}));
    assert_eq!(large.status, 400, "{}", large.body);
    assert!(!large.body.contains("xxxxxxxx"));

    // A body that is not the object the route takes never echoes the value either.
    let wrong = post(json!({"scope": "project:demo", "name": "OK", "value": 42, "extra": VALUE}));
    assert_eq!(wrong.status, 400, "{}", wrong.body);
    assert!(!wrong.body.contains(VALUE));

    let unknown = post(json!({"scope": "project:nope", "name": "OK", "value": VALUE}));
    assert_eq!(unknown.status, 404, "{}", unknown.body);
    assert!(!unknown.body.contains(VALUE));

    let output = daemon.terminate();
    assert!(!common::stderr(&output).contains(VALUE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn with_no_keyed_runtime_the_refusal_names_what_to_do_and_not_the_value() {
    let (_home, _orchestrator, daemon) = rig().await;
    let reply = daemon.post(
        "/v1/secrets",
        &json!({"scope": "project:demo", "name": "OK", "value": VALUE}),
        &[],
    );
    assert_eq!(reply.status, 400, "{}", reply.body);
    assert!(reply.body.contains("fogon runtime key"));
    assert!(!reply.body.contains(VALUE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_secret_is_deleted_and_a_missing_one_is_not_found() {
    let (_home, orchestrator, daemon) = rig().await;
    let _a = orchestrator.runtime("alpha", true).await;
    daemon.post(
        "/v1/secrets",
        &json!({"scope": "project:demo", "name": "GONE", "value": VALUE}),
        &[],
    );
    assert_eq!(daemon.delete("/v1/secrets/project:demo/GONE").status, 204);
    let list = until_ok(&daemon, "/v1/secrets");
    assert_eq!(list["secrets"], json!([]));
    assert_eq!(daemon.delete("/v1/secrets/project:demo/GONE").status, 404);
    assert_eq!(daemon.delete("/v1/secrets/nonsense/GONE").status, 400);
}

#[test]
fn a_local_orchestrator_has_no_runtime_keys_so_it_says_secrets_are_not_supported() {
    let home = Home::new();
    let daemon = home.start(&[]);
    let deadline = Instant::now() + WITHIN;
    loop {
        let reply = daemon.get("/v1/secrets", &[]);
        if reply.status != 409 {
            assert_eq!(reply.status, 501, "{}", reply.body);
            assert_eq!(reply.code(), "not_supported");
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(50));
    }
}
