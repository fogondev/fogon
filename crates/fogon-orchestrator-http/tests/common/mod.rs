//! The router in process: a control plane over the in-memory store, the real hub, waker and
//! token hashing, and `tower`'s `oneshot` as the client.
#![allow(
    unreachable_pub,
    dead_code,
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic
)]

use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode};
use fogon_core::work::application::{
    AuthService, ControlPlane, EmptyPromptSource, Ports, SecretService, TokenKind, TriggerService,
};
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project, WorkspaceName};
use fogon_core::work::testing::{
    FixedClock, InMemoryAuditLog, InMemoryAuthStore, InMemorySecretStore, InMemoryWorkStore,
    SequentialIds, StaticAgentTemplates,
};
use fogon_orchestrator_http::{EventHub, OrchestratorApi, Sha256Tokens, TokioWaker};
use http_body_util::BodyExt;
use serde_json::{Value, json};
use tower::ServiceExt;

pub struct World {
    pub router: Router,
    pub api: OrchestratorApi,
    pub plane: ControlPlane,
    pub auth: AuthService,
    pub auth_store: Arc<InMemoryAuthStore>,
    pub audit_log: Arc<InMemoryAuditLog>,
    pub secret_store: Arc<InMemorySecretStore>,
    pub clock: Arc<FixedClock>,
    pub hub: Arc<EventHub>,
    pub admin: String,
    pub user: String,
    pub operator: String,
}

pub async fn world_with(long_poll_ms: u64) -> World {
    let clock = Arc::new(FixedClock::new(1_000_000));
    let hub = Arc::new(EventHub::with_epoch("0badcafe"));
    let waker = Arc::new(TokioWaker::default());
    let ids = Arc::new(SequentialIds::default());
    let work_store = Arc::new(InMemoryWorkStore::default());
    let plane = ControlPlane::new(Ports {
        store: work_store.clone(),
        clock: clock.clone(),
        ids: ids.clone(),
        bus: hub.clone(),
        waker: waker.clone(),
        prompts: Arc::new(EmptyPromptSource),
    })
    .with_templates(Arc::new(StaticAgentTemplates::generic()));
    let auth_store = Arc::new(InMemoryAuthStore::default());
    let auth = AuthService::new(
        auth_store.clone(),
        Arc::new(Sha256Tokens),
        clock.clone(),
        ids,
    );
    let admin = auth
        .issue(TokenKind::Admin, "root", None)
        .await
        .expect("admin")
        .secret;
    let user = auth
        .issue(TokenKind::User, "app", None)
        .await
        .expect("user")
        .secret;
    let operator = auth
        .issue(TokenKind::Operator, "operator", None)
        .await
        .expect("operator")
        .secret;
    let audit_log = Arc::new(InMemoryAuditLog::default());
    let secret_store = Arc::new(InMemorySecretStore::default());
    let triggers = TriggerService::new(work_store.clone(), plane.clone(), clock.clone());
    let secrets = SecretService::new(
        secret_store.clone(),
        work_store,
        auth_store.clone(),
        clock.clone(),
    );
    let api = OrchestratorApi::new(plane.clone(), auth.clone(), waker, hub.clone())
        .with_audit_log(audit_log.clone())
        .with_secrets(secrets)
        .with_triggers(triggers)
        .with_long_poll_ms(long_poll_ms);
    let router = api.router();
    plane
        .apply_project(Project::new(
            "fogon",
            KeyPrefix::new("FOGO").expect("prefix"),
            AgentProfile::new("claude-code"),
        ))
        .await
        .expect("project");
    World {
        router,
        api,
        plane,
        auth,
        auth_store,
        audit_log,
        secret_store,
        clock,
        hub,
        admin,
        user,
        operator,
    }
}

pub async fn world() -> World {
    world_with(150).await
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Value,
}

impl Reply {
    pub fn code(&self) -> &str {
        self.body["error"]["code"].as_str().unwrap_or("")
    }
}

pub fn build(
    method: Method,
    uri: &str,
    token: Option<&str>,
    protocol: Option<&str>,
    body: Option<&Value>,
) -> Request<Body> {
    let mut request = Request::builder().method(method).uri(uri);
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    if let Some(protocol) = protocol {
        request = request.header("fogon-protocol", protocol);
    }
    match body {
        Some(body) => request
            .header("content-type", "application/json")
            .body(Body::from(body.to_string())),
        None => request.body(Body::empty()),
    }
    .expect("request")
}

impl World {
    pub async fn send(&self, request: Request<Body>) -> Reply {
        let response = self
            .router
            .clone()
            .oneshot(request)
            .await
            .expect("response");
        let (parts, body) = response.into_parts();
        let bytes = body.collect().await.expect("body").to_bytes();
        let body = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        Reply {
            status: parts.status,
            headers: parts.headers,
            body,
        }
    }

    /// A call with the protocol header, as a runtime or a CLI makes it.
    pub async fn call(&self, method: Method, uri: &str, token: &str, body: Option<Value>) -> Reply {
        self.send(build(method, uri, Some(token), Some("1"), body.as_ref()))
            .await
    }

    pub async fn registration_token(&self) -> String {
        self.call(
            Method::POST,
            "/v1/runtimes/tokens",
            &self.admin,
            Some(json!({"label": "boot"})),
        )
        .await
        .body["token"]
            .as_str()
            .expect("token")
            .to_owned()
    }

    /// Makes a workspace exist for the work and the auth side, and returns an administrator
    /// token and a project of it named `{name}-project` (prefix `name` upper-cased).
    pub async fn workspace(&self, name: &str) -> String {
        let workspace = WorkspaceName::new(name).expect("workspace name");
        self.plane
            .create_workspace(workspace.clone())
            .await
            .expect("workspace");
        self.auth_store.add_workspace(&workspace);
        self.plane
            .apply_project(
                Project::new(
                    &format!("{name}-project"),
                    KeyPrefix::new(&name.to_uppercase()).expect("prefix"),
                    AgentProfile::new("claude-code"),
                )
                .in_workspace(workspace.clone()),
            )
            .await
            .expect("project");
        self.auth
            .issue_in(TokenKind::Admin, Some(&workspace), "ws admin", None)
            .await
            .expect("admin")
            .secret
    }

    /// Registers a runtime with a registration token the administrator `admin` issued and returns
    /// its token and id.
    pub async fn register_with(&self, admin: &str, name: &str) -> (String, String) {
        let registration = self
            .call(
                Method::POST,
                "/v1/runtimes/tokens",
                admin,
                Some(json!({"label": "boot"})),
            )
            .await
            .body["token"]
            .as_str()
            .expect("token")
            .to_owned();
        let reply = self
            .call(
                Method::POST,
                "/v1/runtimes/register",
                &registration,
                Some(json!({
                    "name": name, "labels": ["mac"], "providers": ["claude-code"],
                    "launchers": ["host"], "capacity": 2
                })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.body);
        (
            reply.body["token"].as_str().expect("token").to_owned(),
            reply.body["runtime_id"].as_str().expect("id").to_owned(),
        )
    }

    /// Registers a runtime and returns its token and id.
    pub async fn register(&self, name: &str) -> (String, String) {
        let registration = self.registration_token().await;
        let reply = self
            .call(
                Method::POST,
                "/v1/runtimes/register",
                &registration,
                Some(json!({
                    "name": name, "labels": ["mac"], "providers": ["claude-code"],
                    "launchers": ["host"], "capacity": 2
                })),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.body);
        (
            reply.body["token"].as_str().expect("token").to_owned(),
            reply.body["runtime_id"].as_str().expect("id").to_owned(),
        )
    }

    /// Posts a first message and returns the ticket key.
    pub async fn post_first_message(&self, text: &str) -> String {
        let reply = self
            .call(
                Method::POST,
                "/v1/projects/fogon/messages",
                &self.user,
                Some(json!({"text": text})),
            )
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{:?}", reply.body);
        reply.body["ticket"]["key"]
            .as_str()
            .expect("key")
            .to_owned()
    }

    pub async fn claim(&self, runtime_token: &str) -> Reply {
        self.call(
            Method::POST,
            "/v1/runtime/claim",
            runtime_token,
            Some(json!({"free_slots": 1})),
        )
        .await
    }
}

pub fn event(seq: u64, text: &str) -> Value {
    json!({"seq": seq, "at": 5, "kind": "text", "payload": text})
}

pub async fn within<T>(ms: u64, future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_millis(ms), future)
        .await
        .expect("in time")
}
