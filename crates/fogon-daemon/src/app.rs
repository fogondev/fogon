//! The HTTP application: the request checks every request goes through, the error model and the
//! routes of part C1 (`GET /v1/health`, `GET /v1/kitchen`).

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use std::convert::Infallible;
use std::time::Duration;

use axum::body::Bytes;
use axum::body::{Body, to_bytes};
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, Request, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN, VARY,
    WWW_AUTHENTICATE,
};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::{Mutex, mpsc, watch};
use tokio_stream::StreamExt;
use tokio_stream::wrappers::ReceiverStream;

use crate::agent_memory;
use crate::agents;
use crate::approvals::{Approvals, Failure as ApprovalFailure};
use crate::chat::{Chat, ChatFailure, SendInvalid, SendRequest, idempotency_key};
use crate::conversations;
use crate::engine::FireFailure;
use crate::engine::{Engine, ServiceError};
use crate::events::EventLog;
use crate::pass::{ActionFailure, MergeRequest, PassFailure};
use crate::problems::Failure as ProblemFailure;
use crate::projects::{self, Loaded};
use crate::query::{self, Pairs};
use crate::secrets;
use crate::setup;
use crate::sse::{Stream, pump};
use crate::swap::Swap;
use crate::sync;

/// The contract version this daemon implements (`info.version` of `fogond.yaml`).
pub(crate) const CONTRACT_VERSION: &str = "2.15.0";

/// The origins of the desktop app's webview.
const APP_ORIGINS: [&str; 3] = [
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

/// The largest body of a `POST`.
const MAX_BODY: usize = 16 * 1024;
/// The body of `POST /v1/secrets`: a value of 16 KiB whose every character JSON escapes with two
/// bytes, and the rest of the object. A larger value is a `400` of its own, not a `413`.
const MAX_SECRET_BODY: usize = 40 * 1024;

/// What the handlers and the checks need.
pub(crate) struct App {
    /// The per-start API token.
    pub(crate) token: String,
    /// The port bound.
    pub(crate) port: u16,
    /// Allowed origins: the app's plus `--allow-origin`.
    pub(crate) origins: Vec<String>,
    /// `GET /v1/health` body, but for the collector's last result (the engine's).
    pub(crate) health: Value,
    /// The collector and the board; `None` in setup mode.
    pub(crate) engine: Option<Arc<Engine>>,
    /// The event log, in every mode.
    pub(crate) events: Arc<EventLog>,
    /// Becomes `true` when the daemon is stopping: every stream ends.
    pub(crate) stop: watch::Receiver<bool>,
    /// What was loaded: the factory (`None` in setup mode) and the folders it came from. Replaced
    /// by [`App::reload`] when the projects change.
    pub(crate) loaded: Swap<Loaded>,
    /// The factory file in use.
    pub(crate) config: PathBuf,
    /// The machine's list of opened folders (`~/.fogon/folders.yaml`).
    pub(crate) folders: PathBuf,
    /// One change of the projects at a time: the list, the folder and the reload go together.
    pub(crate) projects_lock: Mutex<()>,
    /// The canonical `$HOME`, or `None` when it cannot be resolved (every inspect then fails).
    pub(crate) home: Option<PathBuf>,
    /// One doctor run at a time.
    pub(crate) doctor_lock: Mutex<()>,
    /// One setup check at a time.
    pub(crate) check_lock: Mutex<()>,
}

impl App {
    /// The app's origins and the extra ones.
    pub(crate) fn origins(extra: &[String]) -> Vec<String> {
        APP_ORIGINS
            .iter()
            .map(|origin| (*origin).to_owned())
            .chain(extra.iter().cloned())
            .collect()
    }
}

/// The router, with the checks in front of every route.
pub(crate) fn router(app: Arc<App>) -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/kitchen", get(kitchen))
        .route("/v1/service", get(service))
        .route("/v1/kitchen/state", get(kitchen_state))
        .route("/v1/issues/{key}/pass", get(pass))
        .route("/v1/issues/{key}/check", get(issue_check))
        .route("/v1/issues/{key}/merge", post(merge))
        .route("/v1/events", get(events))
        .route("/v1/doctor", get(setup::doctor))
        .route("/v1/setup/check", get(setup::setup_check))
        .route("/v1/setup/orchestrator", get(setup::setup_orchestrator))
        .route("/v1/setup/projects/inspect", post(setup::inspect))
        .route("/v1/setup/projects", post(projects::bring))
        .route("/v1/projects", get(projects::list))
        .route("/v1/workspaces", get(workspaces))
        .route("/v1/projects/{project}", delete(projects::remove))
        .route("/v1/projects/{project}/tickets", post(fire_ticket))
        .route("/v1/agents", get(agents::list).post(agents::create))
        .route(
            "/v1/agents/{agent}",
            get(agents::get_one)
                .post(agents::update)
                .delete(agents::delete),
        )
        .route(
            "/v1/agents/{agent}/memory/proposals",
            get(agent_memory::list),
        )
        .route(
            "/v1/agents/{agent}/memory/proposals/{id}/approve",
            post(agent_memory::approve),
        )
        .route(
            "/v1/agents/{agent}/memory/proposals/{id}/reject",
            post(agent_memory::reject),
        )
        .route("/v1/agent-templates", get(agents::templates))
        .route("/v1/projects/{project}/agents", post(agents::assign))
        .route(
            "/v1/projects/{project}/agents/{agent}",
            delete(agents::unassign),
        )
        .route(
            "/v1/projects/{project}/default-agent",
            post(agents::set_default),
        )
        .merge(conversations::routes())
        .merge(crate::workspace_tickets::routes())
        .merge(secrets::routes())
        .route("/v1/sync/plan", get(sync::plan))
        .route("/v1/sync", post(sync::apply))
        .route("/v1/activity", get(activity))
        .route("/v1/stats", get(stats))
        .route("/v1/chat/{project}", get(chat_get))
        .route("/v1/chat/{project}/chats", post(chat_create))
        .route("/v1/chat/{project}/chats/{chat}", get(chat_one))
        .route(
            "/v1/chat/{project}/chats/{chat}/messages",
            get(chat_messages).post(chat_send),
        )
        .route("/v1/problems", get(problems_list))
        .route("/v1/problems/{id}/resolve", post(problems_resolve))
        .route("/v1/approvals", get(approvals_list))
        .route("/v1/approvals/{card}/allow", post(approvals_allow))
        .route("/v1/approvals/{card}/dismiss", post(approvals_dismiss))
        .route("/v1/approvals/{card}/installed", post(approvals_installed))
        .fallback(|| async { failure(StatusCode::NOT_FOUND, "not_found", "no such route") })
        .method_not_allowed_fallback(|| async {
            failure(StatusCode::NOT_FOUND, "not_found", "no such route")
        })
        .layer(middleware::from_fn_with_state(app.clone(), envelope))
        .with_state(app)
}

async fn health(State(app): State<Arc<App>>) -> Json<Value> {
    let mut body = app.health.clone();
    if let (Some(engine), Some(collector)) = (&app.engine, body["collector"].as_object_mut())
        && let Value::Object(last) = engine.collector()
    {
        collector.extend(last);
    }
    Json(body)
}

/// `GET /v1/service?project=<name>`: the board as last collected.
async fn service(State(app): State<Arc<App>>, Query(query): Query<ServiceQuery>) -> Response {
    let Some(engine) = &app.engine else {
        return failure(
            StatusCode::CONFLICT,
            "setup_required",
            "there is no factory.yaml yet: finish the setup first",
        );
    };
    match engine.service(query.project.as_deref()).await {
        Ok(body) => Json(body).into_response(),
        Err(ServiceError::UnknownProject) => {
            failure(StatusCode::NOT_FOUND, "not_found", "no such project")
        }
        Err(ServiceError::State) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the state could not be read",
        ),
    }
}

/// The query of `GET /v1/service`.
#[derive(Deserialize)]
struct ServiceQuery {
    project: Option<String>,
}

/// `GET /v1/kitchen/state`: what the mascot shows.
async fn kitchen_state(State(app): State<Arc<App>>) -> Response {
    let Some(engine) = &app.engine else {
        return failure(
            StatusCode::CONFLICT,
            "setup_required",
            "there is no factory.yaml yet: finish the setup first",
        );
    };
    match engine.kitchen_state().await {
        Ok(body) => Json(body).into_response(),
        Err(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the state could not be read",
        ),
    }
}

/// The query string as decoded pairs. A string the extractor cannot read is as invalid as any
/// other bad value, and answers in the contract's error shape, not the extractor's plain text.
pub(crate) type Params = Result<Query<Pairs>, QueryRejection>;

/// `GET /v1/workspaces`: the workspaces of the orchestrator, `default` first (D140).
async fn workspaces(State(app): State<Arc<App>>) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    match engine.workspaces().await {
        Ok(names) => {
            let workspaces: Vec<Value> = names.iter().map(|name| json!({"name": name})).collect();
            Json(json!({"workspaces": workspaces})).into_response()
        }
        Err(_) => unreadable(),
    }
}

/// `GET /v1/issues/{key}/pass`: the pull requests of one issue and what each station checked.
async fn pass(State(app): State<Arc<App>>, Path(key): Path<String>) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    match engine.pass(&key).await {
        Ok(body) => Json(body).into_response(),
        Err(PassFailure::NotFound) => failure(StatusCode::NOT_FOUND, "not_found", "no such issue"),
        Err(PassFailure::Upstream(message)) => {
            failure(StatusCode::BAD_GATEWAY, "orchestrator_unavailable", message)
        }
        Err(PassFailure::State) => unreadable(),
    }
}

/// `GET /v1/issues/{key}/check`: the final check (D102) of each open pull request of one issue.
async fn issue_check(State(app): State<Arc<App>>, Path(key): Path<String>) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    match engine.check(&key).await {
        Ok(body) => Json(body).into_response(),
        Err(PassFailure::NotFound) => failure(StatusCode::NOT_FOUND, "not_found", "no such issue"),
        Err(PassFailure::Upstream(message)) => {
            failure(StatusCode::BAD_GATEWAY, "orchestrator_unavailable", message)
        }
        Err(PassFailure::State) => unreadable(),
    }
}

/// The `Idempotency-Key` of a write: none, valid, or the `400` to answer with.
fn write_key(headers: &HeaderMap) -> Result<Option<&str>, Response> {
    match headers.get("idempotency-key").map(HeaderValue::to_str) {
        None => Ok(None),
        Some(Ok(key)) if idempotency_key(key) => Ok(Some(key)),
        Some(_) => Err(failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the Idempotency-Key must be 1 to 64 letters, digits or hyphens",
        )),
    }
}

/// The answer of a write at the pass.
fn action_answer(result: Result<(u16, Value), ActionFailure>) -> Response {
    match result {
        Ok((status, body)) => (
            StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
            Json(body),
        )
            .into_response(),
        Err(ActionFailure::NotFound) => {
            failure(StatusCode::NOT_FOUND, "not_found", "no such issue")
        }
        Err(ActionFailure::InvalidBody(why)) => {
            failure(StatusCode::BAD_REQUEST, "invalid_body", why)
        }
        Err(ActionFailure::Conflict { message, status }) => {
            let details = status.map(|status| json!({"status": status}));
            let body =
                json!({"error": {"code": "conflict", "message": message, "details": details}});
            (StatusCode::CONFLICT, Json(body)).into_response()
        }
        Err(ActionFailure::NotAllowed(why)) => failure(StatusCode::CONFLICT, "not_allowed", why),
        Err(ActionFailure::Orchestrator(why)) => {
            failure(StatusCode::BAD_GATEWAY, "orchestrator_unavailable", why)
        }
        Err(ActionFailure::Github(why)) => {
            failure(StatusCode::BAD_GATEWAY, "github_unavailable", why)
        }
        Err(ActionFailure::State) => unreadable(),
    }
}

/// `POST /v1/issues/{key}/merge`: every linked pull request at the head the human saw.
async fn merge(
    State(app): State<Arc<App>>,
    Path(key): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    let idempotency = match write_key(&headers) {
        Ok(key) => key,
        Err(response) => return response,
    };
    match MergeRequest::parse(&body) {
        Ok(request) => action_answer(engine.merge(&key, request, idempotency).await),
        Err(error) => action_answer(Err(error)),
    }
}

/// `409 setup_required`: there is no `factory.yaml` yet.
pub(crate) fn setup_required() -> Response {
    failure(
        StatusCode::CONFLICT,
        "setup_required",
        "there is no factory.yaml yet: finish the setup first",
    )
}

fn unreadable() -> Response {
    failure(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal",
        "the state could not be read",
    )
}

/// `GET /v1/activity`: one page of the stored runs, newest first.
async fn activity(State(app): State<Arc<App>>, params: Params) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    let filter = match params {
        Ok(Query(pairs)) => query::activity(&pairs),
        Err(_) => Err("the query is not valid"),
    };
    match filter {
        Err(message) => failure(StatusCode::BAD_REQUEST, "invalid_query", message),
        Ok(filter) => match engine.activity(&filter).await {
            Ok(body) => Json(body).into_response(),
            Err(_) => unreadable(),
        },
    }
}

/// `GET /v1/stats`: the `fogon.stats/v2` document of a period, of one project when `project` is given.
async fn stats(State(app): State<Arc<App>>, params: Params) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    let Ok(Query(pairs)) = params else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_period",
            "the period is not valid",
        );
    };
    let project = match query::project(&pairs) {
        Ok(project) => project,
        Err(message) => return failure(StatusCode::BAD_REQUEST, "invalid_query", message),
    };
    match query::period(&pairs, Engine::now()) {
        Err(message) => failure(StatusCode::BAD_REQUEST, "invalid_period", message),
        Ok((since, until)) => match engine.stats(since, until, project.as_ref()).await {
            Ok(document) => Json(document).into_response(),
            Err(_) => unreadable(),
        },
    }
}

/// The query of `GET /v1/events`.
#[derive(Deserialize)]
struct EventsQuery {
    last_event_id: Option<String>,
}

/// `GET /v1/events`: the event log as Server-Sent Events, resumable with `Last-Event-ID`.
async fn events(
    State(app): State<Arc<App>>,
    Query(query): Query<EventsQuery>,
    headers: HeaderMap,
) -> Response {
    let Some(guard) = app.events.open_stream() else {
        return failure(
            StatusCode::SERVICE_UNAVAILABLE,
            "too_many_streams",
            "too many event streams are open",
        );
    };
    // The header wins over the query; a header that is not text is a malformed id.
    let resume = headers
        .get("last-event-id")
        .map(|value| value.to_str().unwrap_or("\u{0}").to_owned())
        .or(query.last_event_id);
    let subscription = app.events.subscribe(resume.as_deref());
    let hello = json!({
        "epoch": app.events.epoch(),
        "last_event_id": (subscription.last > 0).then(|| app.events.id(subscription.last)),
        "started_at": app.health["started_at"],
        "contract_version": CONTRACT_VERSION,
    });
    let (tx, rx) = mpsc::channel(16);
    tokio::spawn(pump(Stream {
        log: app.events.clone(),
        subscription,
        hello,
        tx,
        stop: app.stop.clone(),
        guard,
    }));
    let frames = ReceiverStream::new(rx).map(|frame| {
        Ok::<_, Infallible>(
            SseEvent::default()
                .id(frame.id)
                .event(frame.kind)
                .data(frame.data),
        )
    });
    Sse::new(frames)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response()
}

async fn kitchen(State(app): State<Arc<App>>) -> Response {
    match (app.factory(), &app.engine) {
        (Some(factory), Some(engine)) => {
            let view = engine.recent_projects().await;
            Json(projects::kitchen(&factory, &view)).into_response()
        }
        _ => failure(
            StatusCode::CONFLICT,
            "setup_required",
            "there is no factory.yaml yet: finish the setup first",
        ),
    }
}

/// An error response in the contract's shape.
pub(crate) fn failure(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({"error": {"code": code, "message": message}});
    (status, Json(body)).into_response()
}

/// Runs `work` in its own task, so it is not cut short when the connection closes: the server
/// drops the handler of a request whose client left, which would stop a write half done and let the
/// next one start while the first is still on its blocking thread.
async fn to_the_end(work: impl Future<Output = Response> + Send + 'static) -> Response {
    tokio::spawn(work).await.unwrap_or_else(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the request could not be run",
        )
    })
}

/// The checks of "Request checks", in order, then the headers every response carries.
async fn envelope(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let origin = request
        .headers()
        .get(ORIGIN)
        .map(|value| value.to_str().unwrap_or("\u{0}").to_owned());
    // A write runs to its end even when the client leaves (see `to_the_end`).
    let writes = matches!(*request.method(), Method::POST | Method::DELETE);
    let mut response = if writes {
        let (shared, origin) = (app.clone(), origin.clone());
        to_the_end(async move { check(&shared, request, origin.as_deref(), next).await }).await
    } else {
        check(&app, request, origin.as_deref(), next).await
    };
    let headers = response.headers_mut();
    headers.insert(CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    let allowed = origin
        .as_deref()
        .filter(|origin| app.origins.iter().any(|known| known == origin));
    if let Some(value) = allowed.and_then(|origin| HeaderValue::from_str(origin).ok()) {
        headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, value);
        headers.insert(VARY, HeaderValue::from_static("Origin"));
    }
    response
}

async fn check(app: &App, request: Request, origin: Option<&str>, next: Next) -> Response {
    let host = request.headers().get(HOST).and_then(|h| h.to_str().ok());
    let port = app.port;
    if host != Some(&format!("127.0.0.1:{port}")) && host != Some(&format!("localhost:{port}")) {
        return failure(
            StatusCode::FORBIDDEN,
            "host_not_allowed",
            "the Host header is not this daemon's address",
        );
    }
    if let Some(origin) = origin
        && !app.origins.iter().any(|known| known == origin)
    {
        return failure(
            StatusCode::FORBIDDEN,
            "origin_not_allowed",
            "this origin is not allowed",
        );
    }
    if origin.is_some() && request.method() == Method::OPTIONS {
        return preflight();
    }
    let given = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "));
    if !given.is_some_and(|given| same(given.as_bytes(), app.token.as_bytes())) {
        let mut response = failure(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "a valid bearer token is required",
        );
        response
            .headers_mut()
            .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        return response;
    }
    if request.method() != Method::POST {
        return next.run(request).await;
    }
    let json_body = request
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(';').next().map(str::trim) == Some("application/json"));
    if !json_body {
        return failure(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "unsupported_media_type",
            "the body must be application/json",
        );
    }
    let limit = if request.uri().path() == "/v1/secrets" {
        MAX_SECRET_BODY
    } else {
        MAX_BODY
    };
    let (parts, body) = request.into_parts();
    match to_bytes(body, limit).await {
        Ok(bytes) => {
            next.run(Request::from_parts(parts, Body::from(bytes)))
                .await
        }
        Err(_) => failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            &format!("the body is larger than {} KiB", limit / 1024),
        ),
    }
}

fn preflight() -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    let headers = response.headers_mut();
    headers.insert(
        ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, DELETE"),
    );
    headers.insert(
        ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("authorization, content-type, idempotency-key, last-event-id"),
    );
    headers.insert(ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    response
}

/// Constant-time equality for tokens of any length (the length itself is not secret).
fn same(a: &[u8], b: &[u8]) -> bool {
    let mut difference = a.len() ^ b.len();
    for (x, y) in a.iter().zip(b) {
        difference |= usize::from(x ^ y);
    }
    difference == 0
}

/// The chat engine, or the `setup_required` answer in setup mode.
async fn chat_of(app: &App) -> Result<&Arc<Chat>, Response> {
    let Some(engine) = &app.engine else {
        return Err(failure(
            StatusCode::CONFLICT,
            "setup_required",
            "there is no factory.yaml yet: finish the setup first",
        ));
    };
    // The roster is what the orchestrator holds now, not what it held at the last event.
    engine.recent_projects().await;
    Ok(engine.chat())
}

fn chat_answer(result: Result<Value, ChatFailure>) -> Response {
    match result {
        Ok(body) => Json(body).into_response(),
        Err(ChatFailure::Unknown) => failure(StatusCode::NOT_FOUND, "not_found", "no such project"),
        Err(ChatFailure::NotAllowed(text)) => failure(StatusCode::CONFLICT, "not_allowed", &text),
        Err(ChatFailure::Unavailable) => failure(
            StatusCode::BAD_GATEWAY,
            "orchestrator_unavailable",
            "the orchestrator could not be reached",
        ),
        Err(ChatFailure::InvalidQuery) => failure(
            StatusCode::BAD_REQUEST,
            "invalid_query",
            "the cursor or the limit is not valid",
        ),
        Err(ChatFailure::NoChat) => failure(StatusCode::NOT_FOUND, "not_found", "no such chat"),
        Err(ChatFailure::Conflict(text)) => failure(StatusCode::CONFLICT, "conflict", &text),
        Err(ChatFailure::NotFound(why)) => failure(StatusCode::NOT_FOUND, "not_found", why),
        Err(ChatFailure::Invalid(why)) => failure(StatusCode::BAD_REQUEST, "invalid_body", why),
    }
}

/// `GET /v1/chat/{project}`: the project's agent and its chats.
async fn chat_get(State(app): State<Arc<App>>, Path(project): Path<String>) -> Response {
    match chat_of(&app).await {
        Ok(chat) => chat_answer(chat.get(&project).await),
        Err(response) => response,
    }
}

/// `GET /v1/chat/{project}/chats/{chat}`.
async fn chat_one(
    State(app): State<Arc<App>>,
    Path((project, chat)): Path<(String, String)>,
) -> Response {
    match chat_of(&app).await {
        Ok(engine) => chat_answer(engine.chat(&project, &chat).await),
        Err(response) => response,
    }
}

/// `POST /v1/chat/{project}/chats`: opens a chat; the body must be exactly `{}`.
async fn chat_create(
    State(app): State<Arc<App>>,
    Path(project): Path<String>,
    body: Bytes,
) -> Response {
    let chat = match chat_of(&app).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let empty = serde_json::from_slice::<Value>(&body)
        .ok()
        .and_then(|value| value.as_object().map(serde_json::Map::is_empty))
        == Some(true);
    if !empty {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the body must be an empty JSON object",
        );
    }
    match chat.create_chat(&project).await {
        Ok(body) => (StatusCode::CREATED, Json(body)).into_response(),
        Err(error) => chat_answer(Err(error)),
    }
}

/// `GET /v1/chat/{project}/chats/{chat}/messages?cursor=&limit=`.
async fn chat_messages(
    State(app): State<Arc<App>>,
    Path((project, chat_id)): Path<(String, String)>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let chat = match chat_of(&app).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let limit = match query.get("limit") {
        None => Some(50),
        Some(text) => text
            .parse::<u8>()
            .ok()
            .filter(|n| (1..=100).contains(n) && text.bytes().all(|b| b.is_ascii_digit())),
    };
    let Some(limit) = limit else {
        return chat_answer(Err(ChatFailure::InvalidQuery));
    };
    chat_answer(
        chat.messages(
            &project,
            &chat_id,
            query.get("cursor").map(String::as_str),
            limit,
        )
        .await,
    )
}

/// `POST /v1/chat/{project}/chats/{chat}/messages`: one human message to the chat's agent.
async fn chat_send(
    State(app): State<Arc<App>>,
    Path((project, chat_id)): Path<(String, String)>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let chat = match chat_of(&app).await {
        Ok(chat) => chat,
        Err(response) => return response,
    };
    let key = match headers.get("idempotency-key").map(HeaderValue::to_str) {
        None => None,
        Some(Ok(key)) if idempotency_key(key) => Some(key),
        Some(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the Idempotency-Key must be 1 to 64 letters, digits or hyphens",
            );
        }
    };
    let request = match SendRequest::parse(&body) {
        Ok(request) => request,
        Err(SendInvalid::Body(why)) => {
            return failure(StatusCode::BAD_REQUEST, "invalid_body", why);
        }
        Err(SendInvalid::Comment) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_comment",
                "the text is longer than 8,000 characters",
            );
        }
    };
    match chat.send(&project, &chat_id, request, key).await {
        Ok(body) => (StatusCode::CREATED, Json(body)).into_response(),
        Err(error) => chat_answer(Err(error)),
    }
}

/// `POST /v1/projects/{project}/tickets` (`fireTicket`): a ticket in `todo` for the project's agent.
async fn fire_ticket(
    State(app): State<Arc<App>>,
    Path(project): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(engine) = app.engine.clone() else {
        return failure(
            StatusCode::CONFLICT,
            "setup_required",
            "there is no factory.yaml yet: finish the setup first",
        );
    };
    let key = match headers.get("idempotency-key").map(HeaderValue::to_str) {
        None => None,
        Some(Ok(key)) if idempotency_key(key) => Some(key.to_owned()),
        Some(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the Idempotency-Key must be 1 to 64 letters, digits or hyphens",
            );
        }
    };
    let Ok(Value::Object(fields)) = serde_json::from_slice::<Value>(&body) else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the body must be a JSON object",
        );
    };
    let text = |name: &str| match fields.get(name) {
        None if name == "description" => Some(String::new()),
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    };
    let known = fields.keys().all(|k| k == "title" || k == "description");
    let (Some(title), Some(description), true) = (text("title"), text("description"), known) else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the body takes a title and an optional description",
        );
    };
    if title.is_empty() || title.chars().count() > 200 || description.chars().count() > 8000 {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the title is 1 to 200 characters and the description at most 8,000",
        );
    }
    to_the_end(async move {
        match engine
            .fire(&project, &title, &description, key.as_deref())
            .await
        {
            Ok(body) => (StatusCode::CREATED, Json(body)).into_response(),
            Err(FireFailure::UnknownProject) => {
                failure(StatusCode::NOT_FOUND, "not_found", "no such project")
            }
            Err(FireFailure::NotAllowed) => failure(
                StatusCode::CONFLICT,
                "not_allowed",
                "this project is not on the orchestrator yet",
            ),
            Err(FireFailure::Conflict) => failure(
                StatusCode::CONFLICT,
                "conflict",
                "the Idempotency-Key was used with another request",
            ),
            Err(FireFailure::Unavailable) => failure(
                StatusCode::BAD_GATEWAY,
                "orchestrator_unavailable",
                "the orchestrator could not be reached",
            ),
        }
    })
    .await
}

/// The approval cards, or the `setup_required` answer in setup mode.
async fn approvals_of(app: &App) -> Result<&Approvals, Response> {
    if let Some(engine) = &app.engine {
        engine.recent_projects().await;
    }
    app.engine
        .as_ref()
        .and_then(|engine| engine.approvals())
        .ok_or_else(|| {
            failure(
                StatusCode::CONFLICT,
                "setup_required",
                "there is no factory.yaml yet: finish the setup first",
            )
        })
}

fn approval_answer(result: Result<Value, ApprovalFailure>) -> Response {
    match result {
        Ok(body) => Json(body).into_response(),
        Err(ApprovalFailure::NotFound) => {
            failure(StatusCode::NOT_FOUND, "not_found", "no such approval card")
        }
        Err(ApprovalFailure::NotAllowed(text)) => {
            failure(StatusCode::CONFLICT, "not_allowed", text)
        }
        Err(ApprovalFailure::Conflict) => failure(
            StatusCode::CONFLICT,
            "conflict",
            "the Idempotency-Key was used with another request",
        ),
        Err(ApprovalFailure::Factory) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "factory.yaml could not be changed",
        ),
        Err(ApprovalFailure::State) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the state could not be read",
        ),
    }
}

pub(crate) fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

/// The body as a JSON object, or the `400 invalid_body` answer.
fn object_body(body: &Bytes) -> Result<serde_json::Map<String, Value>, Response> {
    match serde_json::from_slice::<Value>(body) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the body must be a JSON object",
        )),
    }
}

fn problems_of(app: &App) -> Result<&crate::problems::Problems, Response> {
    app.engine
        .as_ref()
        .map(|engine| engine.problems())
        .ok_or_else(|| {
            failure(
                StatusCode::CONFLICT,
                "setup_required",
                "there is no factory.yaml yet: finish the setup first",
            )
        })
}

fn problem_failure(error: &ProblemFailure) -> Response {
    match error {
        ProblemFailure::NotFound => failure(StatusCode::NOT_FOUND, "not_found", "no such problem"),
        ProblemFailure::NotOpen => {
            failure(StatusCode::CONFLICT, "not_open", "the problem is not open")
        }
        ProblemFailure::State => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the state could not be read",
        ),
    }
}

/// `GET /v1/problems?project=&status=open|resolved`: what the agents reported, open first.
async fn problems_list(
    State(app): State<Arc<App>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let problems = match problems_of(&app) {
        Ok(problems) => problems,
        Err(response) => return response,
    };
    let status = match query.get("status").map(String::as_str) {
        None => None,
        Some(text) => match fogon_core::problem::domain::Status::parse(text) {
            Some(status) => Some(status),
            None => {
                return failure(
                    StatusCode::BAD_REQUEST,
                    "invalid_query",
                    "the status must be open or resolved",
                );
            }
        },
    };
    match problems
        .list(query.get("project").map(String::as_str), status)
        .await
    {
        Ok(body) => Json(body).into_response(),
        Err(error) => problem_failure(&error),
    }
}

/// `POST /v1/problems/{id}/resolve`: the body must be exactly `{}`.
async fn problems_resolve(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    body: Bytes,
) -> Response {
    let problems = match problems_of(&app) {
        Ok(problems) => problems,
        Err(response) => return response,
    };
    match object_body(&body) {
        Ok(map) if map.is_empty() => {}
        Ok(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the body must be an empty JSON object",
            );
        }
        Err(response) => return response,
    }
    match problems.resolve(&id, now_millis()).await {
        Ok(body) => Json(body).into_response(),
        Err(error) => problem_failure(&error),
    }
}

/// `GET /v1/approvals?status=open|allowed|dismissed`.
async fn approvals_list(
    State(app): State<Arc<App>>,
    Query(query): Query<HashMap<String, String>>,
) -> Response {
    let approvals = match approvals_of(&app).await {
        Ok(approvals) => approvals,
        Err(response) => return response,
    };
    let status = match query.get("status").map(String::as_str) {
        None => Some(fogon_core::approval::application::Status::Open),
        Some(text) => fogon_core::approval::application::Status::parse(text),
    };
    let Some(status) = status else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_query",
            "the status must be open, allowed or dismissed",
        );
    };
    approval_answer(approvals.list(status).await)
}

/// `POST /v1/approvals/{card}/allow`: the body is exactly `{"station": ...}`.
async fn approvals_allow(
    State(app): State<Arc<App>>,
    Path(card): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let approvals = match approvals_of(&app).await {
        Ok(approvals) => approvals,
        Err(response) => return response,
    };
    let key = match headers.get("idempotency-key").map(HeaderValue::to_str) {
        None => None,
        Some(Ok(key)) if idempotency_key(key) => Some(key),
        Some(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the Idempotency-Key must be 1 to 64 letters, digits or hyphens",
            );
        }
    };
    let map = match object_body(&body) {
        Ok(map) => map,
        Err(response) => return response,
    };
    let station = match (map.len(), map.get("station").and_then(Value::as_str)) {
        (1, Some(station)) if !station.is_empty() && station.len() <= 64 => station,
        _ => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the body must be exactly {\"station\": <name>}",
            );
        }
    };
    approval_answer(approvals.allow(&card, station, key, now_millis()).await)
}

/// `POST /v1/approvals/{card}/dismiss`: the body must be exactly `{}`.
async fn approvals_dismiss(
    State(app): State<Arc<App>>,
    Path(card): Path<String>,
    body: Bytes,
) -> Response {
    let approvals = match approvals_of(&app).await {
        Ok(approvals) => approvals,
        Err(response) => return response,
    };
    match object_body(&body) {
        Ok(map) if map.is_empty() => {}
        Ok(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the body must be an empty JSON object",
            );
        }
        Err(response) => return response,
    }
    approval_answer(approvals.dismiss(&card, now_millis()).await)
}

/// `POST /v1/approvals/{card}/installed`: the body must be exactly `{}`.
async fn approvals_installed(
    State(app): State<Arc<App>>,
    Path(card): Path<String>,
    body: Bytes,
) -> Response {
    let approvals = match approvals_of(&app).await {
        Ok(approvals) => approvals,
        Err(response) => return response,
    };
    match object_body(&body) {
        Ok(map) if map.is_empty() => {}
        Ok(_) => {
            return failure(
                StatusCode::BAD_REQUEST,
                "invalid_body",
                "the body must be an empty JSON object",
            );
        }
        Err(response) => return response,
    }
    approval_answer(approvals.installed(&card, now_millis()).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_write_whose_future_is_dropped_still_finishes() {
        let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = done.clone();
        let work = to_the_end(async move {
            tokio::time::sleep(Duration::from_millis(50)).await;
            flag.store(true, std::sync::atomic::Ordering::SeqCst);
            StatusCode::OK.into_response()
        });
        // The client leaves: the future is polled once and dropped.
        assert!(
            tokio::time::timeout(Duration::from_millis(5), work)
                .await
                .is_err()
        );
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(done.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn the_query_is_decoded_once_into_ordered_pairs() {
        let uri: axum::http::Uri =
            "/v1/activity?limit=1&limit=2&since=2026-12-01T00:00:00%2B03:00&a=%41+b"
                .parse()
                .unwrap();
        let Query(pairs) = Query::<Pairs>::try_from_uri(&uri).unwrap();
        let get = |name: &str| {
            pairs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        assert_eq!(get("limit"), Some("1"));
        assert_eq!(pairs.iter().filter(|(k, _)| k == "limit").count(), 2);
        // `%2B` is a plus sign; a bare `+` is a space; `%41` is decoded once.
        assert_eq!(get("since"), Some("2026-12-01T00:00:00+03:00"));
        assert_eq!(get("a"), Some("A b"));
        let double: axum::http::Uri = "/v1/activity?issue=%2546OGO-1".parse().unwrap();
        let Query(pairs) = Query::<Pairs>::try_from_uri(&double).unwrap();
        assert_eq!(pairs[0].1, "%46OGO-1");
    }

    #[test]
    fn compares_tokens_of_any_length() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"xyz"));
        assert!(!same(b"abc", b"abcd"));
        assert!(!same(b"", b"a"));
    }
}
