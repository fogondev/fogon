//! The router: every route of `.fogon/contracts/orchestrator.yaml` over the control plane and the
//! auth use cases. Handlers translate and delegate; the rules live in `fogon-core`.

use std::convert::Infallible;
use std::sync::Arc;
use std::task::Poll;
use std::time::{Duration, Instant};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::middleware;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use fogon_core::work::application::wire::{
    AgentDto, AgentRefBody, AgentTemplateDto, AuditEntryDto, ClaimBody, CompletionDto,
    CreateAgentBody, CreateRegistrationBody, CreateTicketBody, CreateTokenBody,
    CreateWorkspaceBody, CreateWorkspaceTicketBody, EventDto, EventsAckDto, EventsBatchDto,
    HeartbeatDto, MessageDto, MoveTicketBody, PostMessageBody, PostedDto, ProjectDto,
    ProjectStatsDto, PutAgentBody, PutKeyBody, PutSecretBody, RegisterBody, RegisteredDto, RunDto,
    RunSecretDto, RuntimeDto, SecretDto, SetWorkspacePrefixBody, TaskDto, TicketDto, TokenDto,
    WorkspaceDto, WorkspaceTicketDto,
};
use fogon_core::work::application::{
    AuditLog, AuditQuery, AuthError, AuthService, Completion, ControlPlane, CreateTicket,
    CreateWorkspaceTicket, NoAuditLog, NoTools, PostMessage, Principal, QueueWaker,
    RegisterRuntime, SecretService, TicketFilter, TokenKind, ToolHost, TriggerService,
};
use fogon_core::work::domain::{
    AgentName, ClaimRequest, DEFAULT_WORKSPACE, DomainError, KeyPrefix, Origin, Project, RunId,
    SecretName, SecretScope, TicketKey, TicketStatus, WorkspaceName,
};
use fogon_core::work::runtime::ToolCall;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_stream::StreamExt as _;
use tokio_stream::wrappers::ReceiverStream;

mod conversations;
mod triggers;

use crate::audit::AuditSlot;
use crate::caller::{
    AsAdmin, AsRuntime, AsUser, Caller, P, PROTOCOL, Q, check_protocol, json_body,
};
use crate::error::ApiError;
use crate::hub::{EventHub, Logged, Start, Subject};

/// The contract version this server implements (`info.version` of `orchestrator.yaml`).
pub const CONTRACT_VERSION: &str = "1.18.0";

/// A JSON body of most routes.
const BODY_MAX: usize = 1024 * 1024;
/// The routes that carry a person's text (a ticket, a message).
const TEXT_MAX: usize = 16 * 1024;
/// The default and the largest page of a list.
const PAGE_DEFAULT: u32 = 100;
const PAGE_MAX: u32 = 500;
/// A registration token lives an hour unless asked, a week at most.
const REGISTRATION_TTL_DEFAULT_S: u32 = 3600;
const REGISTRATION_TTL_MAX_S: u32 = 7 * 24 * 3600;
/// The long-poll's cap (D117), and how long a claim sleeps between looks when nothing wakes it.
pub const LONG_POLL_MAX_MS: u64 = 30_000;

/// How often an open event stream checks that its token is still good.
const STREAM_RECHECK: Duration = Duration::from_secs(1);

/// What the routes run over.
pub(crate) struct Shared {
    pub(crate) plane: ControlPlane,
    pub(crate) auth: AuthService,
    pub(crate) waker: Arc<dyn QueueWaker>,
    pub(crate) tools: Arc<dyn ToolHost>,
    pub(crate) hub: Arc<EventHub>,
    pub(crate) long_poll_max_ms: u64,
    pub(crate) audit: Arc<dyn AuditLog>,
    pub(crate) secrets: Option<SecretService>,
    pub(crate) triggers: Option<TriggerService>,
}

/// The orchestrator's HTTP face: the use cases it serves and the hub its streams read.
#[derive(Clone)]
pub struct OrchestratorApi {
    shared: Arc<Shared>,
}

impl OrchestratorApi {
    /// The API over a control plane, the auth use cases, the waker the control plane wakes and the
    /// hub it publishes to (pass the same waker and hub in the control plane's ports).
    #[must_use]
    pub fn new(
        plane: ControlPlane,
        auth: AuthService,
        waker: Arc<dyn QueueWaker>,
        hub: Arc<EventHub>,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                plane,
                auth: auth.with_events(hub.clone()),
                waker,
                tools: Arc::new(NoTools),
                hub,
                long_poll_max_ms: LONG_POLL_MAX_MS,
                audit: Arc::new(NoAuditLog),
                secrets: None,
                triggers: None,
            }),
        }
    }

    /// Serves the agent's work tools with `tools` (R4); until then every tool is an error.
    #[must_use]
    pub fn with_tools(self, tools: Arc<dyn ToolHost>) -> Self {
        self.rebuilt(|shared| shared.tools = tools)
    }

    /// Keeps the audit trail in `audit`: every state-changing request records who did it (S3).
    /// Until then nothing is recorded and the audit routes list nothing.
    #[must_use]
    pub fn with_audit_log(self, audit: Arc<dyn AuditLog>) -> Self {
        self.rebuilt(|shared| shared.audit = audit)
    }

    /// Keeps the end-to-end encrypted secrets of agents and projects (S6, D143) with `secrets`.
    /// Without it the secret routes answer `501`: an orchestrator that is not given a place to keep
    /// ciphertext keeps none.
    #[must_use]
    pub fn with_secrets(self, secrets: SecretService) -> Self {
        self.rebuilt(|shared| shared.secrets = Some(secrets))
    }

    /// Serves the triggers (S13): their configuration and the signed webhooks that wake agents.
    /// Without it the trigger routes answer `501`.
    #[must_use]
    pub fn with_triggers(self, triggers: TriggerService) -> Self {
        self.rebuilt(|shared| shared.triggers = Some(triggers))
    }

    /// Caps the long-poll lower than the protocol's 30 s (tests use a short one).
    #[must_use]
    pub fn with_long_poll_ms(self, max_ms: u64) -> Self {
        self.rebuilt(|shared| shared.long_poll_max_ms = max_ms.min(LONG_POLL_MAX_MS))
    }

    fn rebuilt(self, change: impl FnOnce(&mut Shared)) -> Self {
        let mut shared = Shared {
            plane: self.shared.plane.clone(),
            auth: self.shared.auth.clone(),
            waker: self.shared.waker.clone(),
            tools: self.shared.tools.clone(),
            hub: self.shared.hub.clone(),
            long_poll_max_ms: self.shared.long_poll_max_ms,
            audit: self.shared.audit.clone(),
            secrets: self.shared.secrets.clone(),
            triggers: self.shared.triggers.clone(),
        };
        change(&mut shared);
        Self {
            shared: Arc::new(shared),
        }
    }

    /// The router of the whole API.
    pub fn router(&self) -> Router {
        router(self.shared.clone())
    }
}

fn router(shared: Arc<Shared>) -> Router {
    Router::new()
        .route("/v1/health", get(health))
        .route("/v1/version", get(version))
        .route("/v1/runtimes/register", post(register))
        .route("/v1/runtime", delete(deregister))
        .route("/v1/runtime/claim", post(claim))
        .route("/v1/runtime/heartbeat", post(heartbeat))
        .route("/v1/runs/{run}/start", post(start_run))
        .route(
            "/v1/runs/{run}/events",
            post(append_events).get(list_run_events),
        )
        .route("/v1/runs/{run}/tools/{tool}", post(call_tool))
        .route("/v1/runs/{run}/complete", post(complete_run))
        .route("/v1/runs/{run}/secrets", get(run_secrets))
        .route("/v1/runtime/key", axum::routing::put(put_runtime_key))
        .merge(user_routes())
        .fallback(|| async { ApiError::not_found() })
        .method_not_allowed_fallback(|| async {
            ApiError::new(
                StatusCode::METHOD_NOT_ALLOWED,
                "method_not_allowed",
                "this route does not take that method",
            )
        })
        .layer(middleware::from_fn_with_state(
            shared.clone(),
            crate::audit::record,
        ))
        .layer(middleware::map_response(headers))
        .with_state(shared)
}

/// The user and admin routes. Each comes twice: namespaced by workspace, and as the alias that
/// means the caller's own workspace (D140). `Caller` resolves the scope once for every handler.
#[allow(clippy::too_many_lines)] // one route per line: a table
fn user_routes() -> Router<Arc<Shared>> {
    Router::new()
        .route(
            "/v1/workspaces",
            get(list_workspaces).post(create_workspace),
        )
        .route(
            "/v1/workspaces/{ws}",
            axum::routing::patch(set_workspace_prefix),
        )
        .route(
            "/v1/workspace-tickets",
            post(create_workspace_ticket).get(list_workspace_tickets),
        )
        .route(
            "/v1/workspaces/{ws}/workspace-tickets",
            post(create_workspace_ticket).get(list_workspace_tickets),
        )
        .route(
            "/v1/workspace-tickets/{key}",
            get(get_workspace_ticket).patch(move_workspace_ticket),
        )
        .route(
            "/v1/workspaces/{ws}/workspace-tickets/{key}",
            get(get_workspace_ticket).patch(move_workspace_ticket),
        )
        .route("/v1/projects", get(list_projects))
        .route("/v1/workspaces/{ws}/projects", get(list_projects))
        .route("/v1/projects/{project}", axum::routing::put(apply_project))
        .route(
            "/v1/workspaces/{ws}/projects/{project}",
            axum::routing::put(apply_project),
        )
        .merge(agent_routes())
        .merge(conversations::routes())
        .route("/v1/runtimes", get(list_runtimes))
        .route("/v1/workspaces/{ws}/runtimes", get(list_runtimes))
        .route("/v1/runtimes/{runtime}", delete(revoke_runtime))
        .route(
            "/v1/workspaces/{ws}/runtimes/{runtime}",
            delete(revoke_runtime),
        )
        .route(
            "/v1/projects/{project}/tickets",
            post(create_ticket).get(list_tickets),
        )
        .route(
            "/v1/workspaces/{ws}/projects/{project}/tickets",
            post(create_ticket).get(list_tickets),
        )
        .route("/v1/projects/{project}/messages", post(start_thread))
        .route(
            "/v1/workspaces/{ws}/projects/{project}/messages",
            post(start_thread),
        )
        .route("/v1/tickets/{key}", get(get_ticket).patch(move_ticket))
        .route(
            "/v1/workspaces/{ws}/tickets/{key}",
            get(get_ticket).patch(move_ticket),
        )
        .route(
            "/v1/tickets/{key}/messages",
            post(post_message).get(list_messages),
        )
        .route(
            "/v1/workspaces/{ws}/tickets/{key}/messages",
            post(post_message).get(list_messages),
        )
        .route("/v1/tickets/{key}/cancel", post(cancel_ticket))
        .route(
            "/v1/workspaces/{ws}/tickets/{key}/cancel",
            post(cancel_ticket),
        )
        .route("/v1/tickets/{key}/runs", get(list_runs))
        .route("/v1/workspaces/{ws}/tickets/{key}/runs", get(list_runs))
        .route(
            "/v1/workspaces/{ws}/runs/{run}/events",
            get(list_run_events),
        )
        .route("/v1/stats", get(stats))
        .route("/v1/workspaces/{ws}/stats", get(stats))
        .route("/v1/events", get(stream_events))
        .route("/v1/workspaces/{ws}/events", get(stream_events))
        .route("/v1/tokens", post(create_token))
        .route("/v1/workspaces/{ws}/tokens", post(create_token))
        .route("/v1/runtimes/tokens", post(create_registration_token))
        .route(
            "/v1/workspaces/{ws}/runtimes/tokens",
            post(create_registration_token),
        )
        .route("/v1/tokens/{id}", delete(revoke_token))
        .route("/v1/workspaces/{ws}/tokens/{id}", delete(revoke_token))
        .route("/v1/audit", get(list_audit))
        .route("/v1/workspaces/{ws}/audit", get(list_audit))
}

/// The agent routes (D138): agents of a workspace, their templates, their assignment to projects
/// and to tickets. Reads are a member's, writes an admin's.
fn agent_routes() -> Router<Arc<Shared>> {
    use axum::routing::put;
    Router::new()
        .route("/v1/agents", get(list_agents).post(create_agent))
        .route(
            "/v1/workspaces/{ws}/agents",
            get(list_agents).post(create_agent),
        )
        .route(
            "/v1/agents/{agent}",
            get(get_agent).put(edit_agent).delete(delete_agent),
        )
        .route(
            "/v1/workspaces/{ws}/agents/{agent}",
            get(get_agent).put(edit_agent).delete(delete_agent),
        )
        .route("/v1/agent-templates", get(list_agent_templates))
        .route(
            "/v1/workspaces/{ws}/agent-templates",
            get(list_agent_templates),
        )
        .route("/v1/projects/{project}/agents", get(list_project_agents))
        .route(
            "/v1/workspaces/{ws}/projects/{project}/agents",
            get(list_project_agents),
        )
        .route(
            "/v1/projects/{project}/agents/{agent}",
            put(assign_agent).delete(unassign_agent),
        )
        .route(
            "/v1/workspaces/{ws}/projects/{project}/agents/{agent}",
            put(assign_agent).delete(unassign_agent),
        )
        .route(
            "/v1/projects/{project}/default-agent",
            put(set_default_agent),
        )
        .route(
            "/v1/workspaces/{ws}/projects/{project}/default-agent",
            put(set_default_agent),
        )
        .route("/v1/tickets/{key}/agent", put(reassign_ticket))
        .route(
            "/v1/workspaces/{ws}/tickets/{key}/agent",
            put(reassign_ticket),
        )
        .merge(secret_routes())
        .merge(triggers::routes())
}

/// The secret routes (S6): an administrator of the workspace stores the ciphertexts of a secret and
/// lists what exists; no route ever returns a ciphertext to a user, and a runtime reads only its
/// own (`/v1/runs/{run}/secrets`).
fn secret_routes() -> Router<Arc<Shared>> {
    use axum::routing::put;
    Router::new()
        .route("/v1/secrets", get(list_secrets))
        .route("/v1/workspaces/{ws}/secrets", get(list_secrets))
        .route(
            "/v1/secrets/{scope}/{name}",
            put(put_secret).delete(delete_secret),
        )
        .route(
            "/v1/workspaces/{ws}/secrets/{scope}/{name}",
            put(put_secret).delete(delete_secret),
        )
}

/// The headers every response carries.
async fn headers(mut response: Response) -> Response {
    let map = response.headers_mut();
    map.insert("fogon-protocol", HeaderValue::from_static(PROTOCOL));
    map.insert("cache-control", HeaderValue::from_static("no-store"));
    map.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    response
}

type Reply = Result<Response, ApiError>;

#[allow(clippy::unnecessary_wraps)] // one shape for every handler
fn ok(body: &impl serde::Serialize) -> Reply {
    Ok(Json(body).into_response())
}

#[allow(clippy::unnecessary_wraps)] // one shape for every handler
fn with_status(status: StatusCode, body: &impl serde::Serialize) -> Reply {
    Ok((status, Json(body)).into_response())
}

#[allow(clippy::unnecessary_wraps)] // one shape for every handler
fn no_content() -> Reply {
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn key_of(text: &str) -> Result<TicketKey, ApiError> {
    Ok(text.parse::<TicketKey>()?)
}

fn page(limit: Option<u32>) -> u32 {
    limit.unwrap_or(PAGE_DEFAULT).clamp(1, PAGE_MAX)
}

fn origin_of(text: Option<&str>, default: Origin) -> Result<Origin, ApiError> {
    let origin = text.map_or(Ok(default), Origin::parse)?;
    // Only an agent's `create_ticket` makes a ticket of origin `agent` (D160): a caller of the API
    // never claims it, whatever it names.
    if origin == Origin::Agent {
        return Err(DomainError::Invalid(
            "origin agent is set only by the create_ticket tool of an agent's run".to_owned(),
        )
        .into());
    }
    Ok(origin)
}

#[derive(Debug, Deserialize)]
struct AuditPaging {
    before: Option<u64>,
    limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct Paging {
    after: Option<u64>,
    limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct TicketQuery {
    status: Option<String>,
    limit: Option<u32>,
}

// ---- public

async fn health() -> Reply {
    ok(&json!({"status": "ok"}))
}

async fn version(headers: HeaderMap) -> Reply {
    check_protocol(&headers, false)?;
    ok(&json!({
        "version": CONTRACT_VERSION,
        "protocol_min": 1,
        "protocol_max": 1,
    }))
}

// ---- the runtime's routes

async fn register(
    State(shared): State<Arc<Shared>>,
    audit: AuditSlot,
    headers: HeaderMap,
    request: Request,
) -> Reply {
    check_protocol(&headers, true)?;
    let secret = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|secret| !secret.is_empty())
        .ok_or_else(ApiError::unauthorized)?
        .to_owned();
    // Who is asking comes before what they sent: a bad token never gets its body read.
    let principal = shared.auth.authenticate(&secret).await?;
    audit.identify(&principal);
    let Principal::Registration { .. } = principal else {
        return Err(ApiError::unauthorized());
    };
    let body: RegisterBody = json_body(request, BODY_MAX).await?;
    let registered = shared
        .auth
        .register(
            &secret,
            &RegisterRuntime {
                name: body.name,
                labels: body.labels,
                providers: body.providers,
                launchers: body.launchers,
                capacity: body.capacity,
                public_key: body.public_key,
            },
        )
        .await?;
    audit.subject(&registered.runtime.name);
    with_status(
        StatusCode::CREATED,
        &RegisteredDto {
            runtime_id: registered.runtime.id,
            name: registered.runtime.name,
            token: registered.token.secret,
            lease_ttl_ms: registered.lease_ttl_ms,
            heartbeat_ms: registered.heartbeat_ms,
            long_poll_max_ms: registered.long_poll_max_ms,
        },
    )
}

async fn deregister(State(shared): State<Arc<Shared>>, caller: Caller<AsRuntime>) -> Reply {
    let (id, name) = caller.runtime()?;
    caller.audit_subject(name);
    shared.auth.deregister(&shared.plane, id).await?;
    no_content()
}

/// Polls a future once, so what it registers is registered; `true` when it already finished.
fn poll_once(future: &mut std::pin::Pin<Box<impl std::future::Future<Output = ()>>>) -> bool {
    let waker = std::task::Waker::noop();
    let mut cx = std::task::Context::from_waker(waker);
    matches!(future.as_mut().poll(&mut cx), Poll::Ready(()))
}

async fn claim(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    request: Request,
) -> Reply {
    let (id, name) = caller.runtime()?;
    let principal = caller.principal.clone();
    // The workspace is the authenticated runtime's, never the request's (D140).
    let workspace = caller.workspace.clone();
    let body: ClaimBody = json_body(request, BODY_MAX).await?;
    let record = shared.auth.seen(id).await?;
    let claim = ClaimRequest {
        runtime: name.to_owned(),
        free_slots: body.free_slots.min(record.capacity),
        providers: record.providers,
        labels: record.labels,
        talk: body.talk,
    };
    if claim.free_slots == 0 {
        return no_content();
    }
    let deadline = Instant::now() + Duration::from_millis(shared.long_poll_max_ms);
    loop {
        // The token and the registration are checked again on every wake: a runtime that left
        // or was revoked while it waited never gets a lease.
        shared.auth.still_valid(&principal).await?;
        let left = deadline.saturating_duration_since(Instant::now());
        let left_ms = u64::try_from(left.as_millis()).unwrap_or(u64::MAX);
        // Register for the wake-up before looking at the queue: a run queued in between rouses us.
        let mut wait = Box::pin(shared.waker.wait(left_ms));
        let woken = poll_once(&mut wait);
        if let Some(task) = shared.plane.claim_in(&workspace, &claim).await? {
            // It may have left between the check and the lease: give the run back.
            if let Err(error) = shared.auth.still_valid(&principal).await {
                shared.plane.release_runtime(name).await?;
                return Err(error.into());
            }
            return ok(&TaskDto::from(&task));
        }
        if left_ms == 0 {
            return no_content();
        }
        if !woken {
            wait.await;
        }
    }
}

async fn heartbeat(State(shared): State<Arc<Shared>>, caller: Caller<AsRuntime>) -> Reply {
    let (id, name) = caller.runtime()?;
    shared.auth.seen(id).await?;
    let reply = shared.plane.heartbeat(name).await?;
    ok(&HeartbeatDto::from(&reply))
}

async fn start_run(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    P(run): P<String>,
) -> Reply {
    let (_, name) = caller.runtime()?;
    let run = shared.plane.start(&RunId::new(run), name).await?;
    ok(&RunDto::from(&run))
}

async fn append_events(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    P(run): P<String>,
    request: Request,
) -> Reply {
    let (_, name) = caller.runtime()?;
    let run = RunId::new(run);
    let batch: EventsBatchDto = json_body(request, BODY_MAX).await?;
    let events = batch
        .events
        .into_iter()
        .map(|event| event.into_event(&run))
        .collect::<Result<Vec<_>, _>>()?;
    let ack = shared.plane.append_events(&run, name, &events).await?;
    ok(&EventsAckDto::from(&ack))
}

async fn call_tool(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    P((run, tool)): P<(String, String)>,
    request: Request,
) -> Reply {
    let (_, name) = caller.runtime()?;
    let valid = (1..=64).contains(&tool.len())
        && tool.starts_with(|c: char| c.is_ascii_lowercase())
        && tool
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !valid {
        return Err(ApiError::invalid(
            "a tool name is lowercase letters, digits and '_'",
        ));
    }
    let body: Value = json_body(request, BODY_MAX).await?;
    let arguments = body
        .get("arguments")
        .ok_or_else(|| ApiError::invalid("the body needs `arguments`"))?;
    let held = shared.plane.held_run(&RunId::new(run), name).await?;
    let reply = shared
        .tools
        .call(
            &held,
            &ToolCall {
                tool,
                arguments: arguments.to_string(),
            },
        )
        .await;
    ok(&json!({"content": reply.content, "is_error": reply.is_error}))
}

async fn complete_run(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    P(run): P<String>,
    request: Request,
) -> Reply {
    let (_, name) = caller.runtime()?;
    let body: CompletionDto = json_body(request, BODY_MAX).await?;
    let completion = Completion::try_from(body)?;
    let run = shared
        .plane
        .complete(&RunId::new(run), name, completion)
        .await?;
    ok(&RunDto::from(&run))
}

// ---- the user's routes

async fn list_workspaces(State(shared): State<Arc<Shared>>, caller: Caller<AsUser>) -> Reply {
    let all = shared.plane.workspaces().await?;
    // The operator sees every workspace; anybody else only their own (D140).
    let seen: Vec<WorkspaceDto> = all
        .iter()
        .filter(|workspace| {
            caller
                .principal
                .workspace()
                .is_none_or(|own| *own == workspace.name)
        })
        .map(WorkspaceDto::from)
        .collect();
    ok(&json!({"workspaces": seen}))
}

async fn create_workspace(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    request: Request,
) -> Reply {
    // Only the operator creates workspaces.
    if !matches!(caller.principal, Principal::Operator { .. }) {
        return Err(AuthError::Forbidden.into());
    }
    let body: CreateWorkspaceBody = json_body(request, BODY_MAX).await?;
    let name = WorkspaceName::new(&body.name)?;
    caller.audit_subject(name.as_str());
    let prefix = body.key_prefix.as_deref().map(KeyPrefix::new).transpose()?;
    let existed = shared.plane.workspace(&name).await?.is_some();
    let mut workspace = shared.plane.create_workspace(name.clone()).await?;
    if prefix.is_some() {
        workspace = shared.plane.set_workspace_key_prefix(&name, prefix).await?;
    }
    let status = if existed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    with_status(status, &WorkspaceDto::from(&workspace))
}

/// `PATCH /v1/workspaces/{ws}`: sets or clears the prefix of the workspace's own tickets (an admin
/// of the workspace, or the operator).
async fn set_workspace_prefix(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    request: Request,
) -> Reply {
    let body: SetWorkspacePrefixBody = json_body(request, BODY_MAX).await?;
    let prefix = body.key_prefix.as_deref().map(KeyPrefix::new).transpose()?;
    let workspace = shared
        .plane
        .set_workspace_key_prefix(&caller.workspace, prefix)
        .await?;
    ok(&WorkspaceDto::from(&workspace))
}

async fn create_workspace_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    request: Request,
) -> Reply {
    let body: CreateWorkspaceTicketBody = json_body(request, TEXT_MAX).await?;
    let made = shared
        .plane
        .create_workspace_ticket(
            &caller.workspace,
            CreateWorkspaceTicket {
                title: body.title,
                description: body.description,
                origin: origin_of(body.origin.as_deref(), Origin::Cli)?,
            },
        )
        .await?;
    with_status(StatusCode::CREATED, &WorkspaceTicketDto::from(&made))
}

async fn list_workspace_tickets(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    Q(query): Q<TicketQuery>,
) -> Reply {
    let status = query
        .status
        .as_deref()
        .map(str::parse::<TicketStatus>)
        .transpose()?;
    let tickets = shared
        .plane
        .workspace_tickets_in(&caller.workspace, status, page(query.limit))
        .await?;
    ok(&json!({"tickets": tickets.iter().map(WorkspaceTicketDto::from).collect::<Vec<_>>()}))
}

async fn get_workspace_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
) -> Reply {
    let view = shared
        .plane
        .workspace_ticket_in(&caller.workspace, &key_of(&key)?)
        .await?;
    ok(&WorkspaceTicketDto::from(&view))
}

async fn move_workspace_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
    request: Request,
) -> Reply {
    let key = key_of(&key)?;
    let body: MoveTicketBody = json_body(request, BODY_MAX).await?;
    let to = body.status.parse::<TicketStatus>()?;
    let view = shared
        .plane
        .move_workspace_ticket(&caller.workspace, &key, to)
        .await?;
    ok(&WorkspaceTicketDto::from(&view))
}

async fn list_projects(State(shared): State<Arc<Shared>>, caller: Caller<AsUser>) -> Reply {
    let projects = shared.plane.projects_in(&caller.workspace).await?;
    ok(&json!({"projects": projects.iter().map(ProjectDto::from).collect::<Vec<_>>()}))
}

async fn apply_project(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(name): P<String>,
    request: Request,
) -> Reply {
    let body: ProjectDto = json_body(request, BODY_MAX).await?;
    if body.name != name {
        return Err(ApiError::invalid("the project name must be the path's"));
    }
    // A project lives in the workspace of the route; a body that names another one is a mistake.
    if body.workspace != DEFAULT_WORKSPACE && body.workspace != caller.workspace.as_str() {
        return Err(ApiError::invalid(
            "the project's workspace must be the route's",
        ));
    }
    let project = Project::try_from(body)?.in_workspace(caller.workspace.clone());
    // The name may belong to a project of another workspace: the store answers 409 (D148).
    shared.plane.apply_project(project.clone()).await?;
    // Answer what was stored: applying may have given the project its default agent (T2.1).
    let stored = shared
        .plane
        .project_in(&caller.workspace, &project.name)
        .await?;
    ok(&ProjectDto::from(&stored))
}

async fn list_runtimes(State(shared): State<Arc<Shared>>, caller: Caller<AsUser>) -> Reply {
    let runtimes = shared.auth.runtimes_in(&caller.workspace).await?;
    ok(&json!({"runtimes": runtimes.iter().map(RuntimeDto::from).collect::<Vec<_>>()}))
}

async fn revoke_runtime(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(runtime): P<String>,
) -> Reply {
    shared
        .auth
        .revoke_runtime_in(&caller.workspace, &shared.plane, &runtime)
        .await?;
    no_content()
}

// ---- secrets (S6, D143)

fn secret_service(shared: &Shared) -> Result<&SecretService, ApiError> {
    shared.secrets.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            "secrets_unavailable",
            "this orchestrator keeps no secrets",
        )
    })
}

fn secret_key(scope: &str, name: &str) -> Result<(SecretScope, SecretName), ApiError> {
    Ok((SecretScope::parse(scope)?, SecretName::new(name)?))
}

async fn list_secrets(State(shared): State<Arc<Shared>>, caller: Caller<AsAdmin>) -> Reply {
    let secrets = secret_service(&shared)?.list(&caller.workspace).await?;
    ok(&json!({"secrets": secrets.iter().map(SecretDto::from).collect::<Vec<_>>()}))
}

async fn put_secret(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P((scope, name)): P<(String, String)>,
    request: Request,
) -> Reply {
    let (scope, name) = secret_key(&scope, &name)?;
    caller.audit_subject(&format!("{scope}/{name}"));
    let body: PutSecretBody = json_body(request, BODY_MAX).await?;
    let stored = secret_service(&shared)?
        .put(&caller.workspace, &scope, &name, &body.ciphertexts)
        .await?;
    ok(&SecretDto::from(&stored))
}

async fn delete_secret(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P((scope, name)): P<(String, String)>,
) -> Reply {
    let (scope, name) = secret_key(&scope, &name)?;
    secret_service(&shared)?
        .delete(&caller.workspace, &scope, &name)
        .await?;
    no_content()
}

/// The secrets of a run the runtime holds, each with the runtime's own ciphertext (or none).
async fn run_secrets(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    P(run): P<String>,
) -> Reply {
    let (_, name) = caller.runtime()?;
    let held = shared.plane.held_run(&RunId::new(run), name).await?;
    let Some(service) = &shared.secrets else {
        // No secret store: a run has none, whatever its agent is called.
        return ok(&json!({"secrets": Vec::<RunSecretDto>::new()}));
    };
    let agent = shared.plane.agent_of_run(&held).await?;
    let secrets = service
        .for_run(&caller.workspace, name, agent.as_ref(), &held.project)
        .await?;
    ok(&json!({"secrets": secrets.iter().map(RunSecretDto::from).collect::<Vec<_>>()}))
}

/// A runtime gives its public key: what clients encrypt its secrets to.
async fn put_runtime_key(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsRuntime>,
    request: Request,
) -> Reply {
    let (id, name) = caller.runtime()?;
    caller.audit_subject(name);
    let body: PutKeyBody = json_body(request, BODY_MAX).await?;
    shared.auth.set_runtime_key(id, &body.public_key).await?;
    no_content()
}

// ---- agents

fn agent_name(text: &str) -> Result<AgentName, ApiError> {
    AgentName::new(text).map_err(|_| ApiError::invalid("the agent's name is not valid"))
}

fn no_agent(name: &AgentName) -> ApiError {
    ApiError::from(fogon_core::work::application::WorkError::NotFound {
        kind: "agent",
        id: name.to_string(),
    })
}

async fn list_agents(State(shared): State<Arc<Shared>>, caller: Caller<AsUser>) -> Reply {
    let agents = shared.plane.agents(&caller.workspace).await?;
    ok(&json!({"agents": agents.iter().map(AgentDto::from).collect::<Vec<_>>()}))
}

async fn get_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(agent): P<String>,
) -> Reply {
    let name = agent_name(&agent)?;
    match shared.plane.agent(&caller.workspace, &name).await? {
        Some(found) => ok(&AgentDto::from(&found)),
        None => Err(no_agent(&name)),
    }
}

async fn create_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    request: Request,
) -> Reply {
    let body: CreateAgentBody = json_body(request, BODY_MAX).await?;
    let name = AgentName::new(&body.name)?;
    caller.audit_subject(name.as_str());
    let made = shared
        .plane
        .create_agent(
            &caller.workspace,
            name,
            body.template.as_deref(),
            body.overrides()?,
        )
        .await?;
    with_status(StatusCode::CREATED, &AgentDto::from(&made))
}

/// A full edit of an agent that exists. Its template (and creation time) are the stored ones: a
/// `template` in the body is ignored, so an edit never changes where an agent came from.
async fn edit_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(agent): P<String>,
    request: Request,
) -> Reply {
    let name = agent_name(&agent)?;
    let body: PutAgentBody = json_body(request, BODY_MAX).await?;
    if body.name != name.as_str() {
        return Err(ApiError::invalid("the agent name must be the path's"));
    }
    if shared
        .plane
        .agent(&caller.workspace, &name)
        .await?
        .is_none()
    {
        return Err(ApiError::not_found());
    }
    let edited = body.into_agent(caller.workspace.clone())?;
    ok(&AgentDto::from(&shared.plane.put_agent(edited).await?))
}

async fn delete_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(agent): P<String>,
) -> Reply {
    let name = agent_name(&agent)?;
    shared.plane.delete_agent(&caller.workspace, &name).await?;
    // Its secrets go with it: an agent created later with the same name must not inherit them.
    if let Some(secrets) = &shared.secrets {
        secrets
            .forget_scope(&caller.workspace, &SecretScope::Agent(name.clone()))
            .await?;
    }
    // Its triggers go with it: a trigger of an agent that is gone would wake nobody.
    if let Some(triggers) = &shared.triggers {
        triggers.forget_agent(&caller.workspace, &name).await?;
    }
    no_content()
}

async fn list_agent_templates(State(shared): State<Arc<Shared>>, _caller: Caller<AsUser>) -> Reply {
    let templates = shared.plane.agent_templates();
    ok(&json!({"templates": templates.iter().map(AgentTemplateDto::from).collect::<Vec<_>>()}))
}

async fn list_project_agents(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(project): P<String>,
) -> Reply {
    let names = shared
        .plane
        .agents_of_project(&caller.workspace, &project)
        .await?;
    let mut agents = Vec::with_capacity(names.len());
    for name in names {
        if let Some(agent) = shared.plane.agent(&caller.workspace, &name).await? {
            agents.push(AgentDto::from(&agent));
        }
    }
    agents.sort_by(|a, b| a.name.cmp(&b.name));
    ok(&json!({"agents": agents}))
}

async fn assign_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P((project, agent)): P<(String, String)>,
) -> Reply {
    shared
        .plane
        .assign_agent(&caller.workspace, &project, &agent_name(&agent)?)
        .await?;
    no_content()
}

async fn unassign_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P((project, agent)): P<(String, String)>,
) -> Reply {
    shared
        .plane
        .unassign_agent(&caller.workspace, &project, &agent_name(&agent)?)
        .await?;
    no_content()
}

/// Makes an agent the default of a project; one that is not assigned yet is assigned by it.
async fn set_default_agent(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(project): P<String>,
    request: Request,
) -> Reply {
    shared.plane.project_in(&caller.workspace, &project).await?;
    let body: AgentRefBody = json_body(request, BODY_MAX).await?;
    let updated = shared
        .plane
        .set_default_agent(&caller.workspace, &project, &agent_name(&body.agent)?)
        .await?;
    ok(&ProjectDto::from(&updated))
}

async fn reassign_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
    request: Request,
) -> Reply {
    let key = key_of(&key)?;
    shared.plane.ticket_in(&caller.workspace, &key).await?;
    let body: AgentRefBody = json_body(request, BODY_MAX).await?;
    let ticket = shared
        .plane
        .reassign_ticket(&key, &agent_name(&body.agent)?)
        .await?;
    ok(&TicketDto::from(&ticket))
}

fn posted(post: &fogon_core::work::application::Posted) -> PostedDto {
    PostedDto {
        ticket: TicketDto::from(&post.ticket),
        message: Some(MessageDto::from(&post.message)),
        run: post.run.as_ref().map(RunDto::from),
        created: post.created,
        replayed: post.replayed,
    }
}

async fn create_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(project): P<String>,
    request: Request,
) -> Reply {
    shared.plane.project_in(&caller.workspace, &project).await?;
    let body: CreateTicketBody = json_body(request, TEXT_MAX).await?;
    let parent = body.parent.as_deref().map(key_of).transpose()?;
    let made = shared
        .plane
        .create_ticket_under(
            CreateTicket {
                project,
                title: body.title,
                description: body.description,
                origin: origin_of(body.origin.as_deref(), Origin::Cli)?,
                send_to_work: body.send_to_work,
            },
            parent.as_ref(),
        )
        .await?;
    with_status(StatusCode::CREATED, &posted(&made))
}

async fn list_tickets(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(project): P<String>,
    Q(query): Q<TicketQuery>,
) -> Reply {
    shared.plane.project_in(&caller.workspace, &project).await?;
    let status = query
        .status
        .as_deref()
        .map(str::parse::<TicketStatus>)
        .transpose()?;
    let tickets = shared
        .plane
        .tickets(
            &TicketFilter {
                project: Some(project),
                status,
            },
            page(query.limit),
        )
        .await?;
    ok(&json!({"tickets": tickets.iter().map(TicketDto::from).collect::<Vec<_>>()}))
}

async fn start_thread(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(project): P<String>,
    request: Request,
) -> Reply {
    shared.plane.project_in(&caller.workspace, &project).await?;
    let body: PostMessageBody = json_body(request, TEXT_MAX).await?;
    let made = shared
        .plane
        .post_message(PostMessage {
            project,
            ticket: None,
            text: body.text,
            submission_id: body.submission_id,
            origin: origin_of(body.origin.as_deref(), Origin::Chat)?,
        })
        .await?;
    let status = if made.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    with_status(status, &posted(&made))
}

async fn get_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
) -> Reply {
    ok(&TicketDto::from(
        &shared
            .plane
            .ticket_in(&caller.workspace, &key_of(&key)?)
            .await?,
    ))
}

async fn move_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
    request: Request,
) -> Reply {
    let key = key_of(&key)?;
    shared.plane.ticket_in(&caller.workspace, &key).await?;
    let body: MoveTicketBody = json_body(request, BODY_MAX).await?;
    let to = body.status.parse::<TicketStatus>()?;
    ok(&TicketDto::from(&shared.plane.move_ticket(&key, to).await?))
}

async fn post_message(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
    request: Request,
) -> Reply {
    let key = key_of(&key)?;
    let ticket = shared.plane.ticket_in(&caller.workspace, &key).await?;
    let body: PostMessageBody = json_body(request, TEXT_MAX).await?;
    let made = shared
        .plane
        .post_message(PostMessage {
            project: ticket.project,
            ticket: Some(key),
            text: body.text,
            submission_id: body.submission_id,
            origin: origin_of(body.origin.as_deref(), Origin::Chat)?,
        })
        .await?;
    let status = if made.replayed {
        StatusCode::OK
    } else {
        StatusCode::CREATED
    };
    with_status(status, &posted(&made))
}

async fn list_messages(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
    Q(paging): Q<Paging>,
) -> Reply {
    let key = key_of(&key)?;
    shared.plane.ticket_in(&caller.workspace, &key).await?;
    let after = u32::try_from(paging.after.unwrap_or(0)).unwrap_or(u32::MAX);
    let messages = shared.plane.thread(&key, after, page(paging.limit)).await?;
    ok(&json!({"messages": messages.iter().map(MessageDto::from).collect::<Vec<_>>()}))
}

async fn cancel_ticket(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
) -> Reply {
    let key = key_of(&key)?;
    shared.plane.ticket_in(&caller.workspace, &key).await?;
    ok(&TicketDto::from(&shared.plane.cancel_ticket(&key).await?))
}

async fn list_runs(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(key): P<String>,
) -> Reply {
    let key = key_of(&key)?;
    shared.plane.ticket_in(&caller.workspace, &key).await?;
    let runs = shared.plane.runs(&key).await?;
    ok(&json!({"runs": runs.iter().map(RunDto::from).collect::<Vec<_>>()}))
}

async fn list_run_events(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(run): P<String>,
    Q(paging): Q<Paging>,
) -> Reply {
    let run = RunId::new(run);
    shared.plane.run_in(&caller.workspace, &run).await?;
    let events = shared
        .plane
        .run_events(&run, paging.after.unwrap_or(0), page(paging.limit))
        .await?;
    ok(&json!({"events": events.iter().map(EventDto::from).collect::<Vec<_>>()}))
}

async fn stats(State(shared): State<Arc<Shared>>, caller: Caller<AsUser>) -> Reply {
    let stats = shared.plane.stats_in(&caller.workspace).await?;
    ok(&json!({"projects": stats.iter().map(ProjectStatsDto::from).collect::<Vec<_>>()}))
}

// ---- events

fn frame(id: String, kind: &str, data: &str) -> SseEvent {
    SseEvent::default().id(id).event(kind).data(data)
}

/// Whether the event is about something of `scope`: what the stream of a workspace carries (D140).
/// What cannot be placed (it is gone) is not sent.
async fn in_scope(shared: &Shared, scope: &WorkspaceName, event: &Logged) -> bool {
    let owner = match &event.subject {
        Subject::Ticket(key) => shared.plane.workspace_of_ticket(key).await.ok().flatten(),
        Subject::Run(run) => shared.plane.workspace_of_run(run).await.ok().flatten(),
        Subject::Workspace(workspace) => Some(workspace.clone()),
    };
    owner.as_ref() == Some(scope)
}

#[allow(clippy::too_many_lines)] // one story: open, replay, filter, recheck the token
async fn stream_events(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    headers: HeaderMap,
) -> Reply {
    let principal = caller.principal.clone();
    let scope = caller.workspace.clone();
    let shared_for_scope = shared.clone();
    let auth = shared.auth.clone();
    let hub = shared.hub.clone();
    let Some(guard) = hub.open_stream() else {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "too_many_streams",
            "too many event streams are open",
        ));
    };
    let resume = headers
        .get("last-event-id")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned);
    let subscription = hub.subscribe(resume.as_deref());
    let (tx, rx) = mpsc::channel::<SseEvent>(16);
    let mut stop = hub.stopped();
    tokio::spawn(async move {
        let _guard = guard;
        let epoch = json!({"epoch": hub.epoch()}).to_string();
        let first = match subscription.start {
            Start::Hello => Some(("hello", subscription.newest.clone())),
            Start::Resync => Some(("resync", subscription.newest.clone())),
            Start::Replay => None,
        };
        if let Some((kind, id)) = first
            && tx.send(frame(id, kind, &epoch)).await.is_err()
        {
            return;
        }
        for event in &subscription.replay {
            if !in_scope(&shared_for_scope, &scope, event).await {
                continue;
            }
            if tx
                .send(frame(hub.id(event.seq), event.kind, &event.data))
                .await
                .is_err()
            {
                return;
            }
        }
        let mut live = subscription.live;
        let mut recheck = tokio::time::interval(STREAM_RECHECK);
        recheck.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        recheck.tick().await;
        loop {
            let next = tokio::select! {
                () = async { let _ = stop.wait_for(|stopping| *stopping).await; } => return,
                () = tx.closed() => return,
                _ = recheck.tick() => {
                    // A token revoked while the stream is open ends it.
                    if auth.still_valid(&principal).await.is_err() {
                        return;
                    }
                    continue;
                }
                received = live.recv() => received,
            };
            let sent = match next {
                Ok(event) => {
                    if !in_scope(&shared_for_scope, &scope, &event).await {
                        continue;
                    }
                    tx.send(frame(hub.id(event.seq), event.kind, &event.data))
                        .await
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {
                    tx.send(frame(hub.newest(), "resync", &epoch)).await
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
            };
            if sent.is_err() {
                return;
            }
        }
    });
    let frames = ReceiverStream::new(rx).map(Ok::<_, Infallible>);
    Ok(Sse::new(frames)
        .keep_alive(
            KeepAlive::new()
                .interval(Duration::from_secs(15))
                .text("keep-alive"),
        )
        .into_response())
}

// ---- tokens

async fn create_token(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    request: Request,
) -> Reply {
    let body: CreateTokenBody = json_body(request, BODY_MAX).await?;
    let kind = if body.admin {
        TokenKind::Admin
    } else {
        TokenKind::User
    };
    let issued = shared
        .auth
        .issue_in(kind, Some(&caller.workspace), &body.label, None)
        .await?;
    caller.audit_subject(&issued.record.id);
    with_status(StatusCode::CREATED, &TokenDto::from(&issued))
}

async fn create_registration_token(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    request: Request,
) -> Reply {
    let body: CreateRegistrationBody = json_body(request, BODY_MAX).await?;
    let seconds = body.ttl_seconds.unwrap_or(REGISTRATION_TTL_DEFAULT_S);
    if !(1..=REGISTRATION_TTL_MAX_S).contains(&seconds) {
        return Err(ApiError::invalid("ttl_seconds is 1 to 604800"));
    }
    let issued = shared
        .auth
        .issue_in(
            TokenKind::Registration,
            Some(&caller.workspace),
            &body.label,
            Some(i64::from(seconds) * 1000),
        )
        .await?;
    caller.audit_subject(&issued.record.id);
    with_status(StatusCode::CREATED, &TokenDto::from(&issued))
}

async fn revoke_token(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(id): P<String>,
) -> Reply {
    shared.auth.revoke_in(&caller.workspace, &id).await?;
    no_content()
}

// ---- the audit trail

/// The audit of the route's workspace, newest first: an administrator's own workspace, or any one
/// for the operator. The operator-level entries (a workspace created) show to the operator in
/// `default`'s view, the one its alias names.
async fn list_audit(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    Q(query): Q<AuditPaging>,
) -> Reply {
    let with_operator_level = matches!(caller.principal, Principal::Operator { .. })
        && caller.workspace == WorkspaceName::default();
    let entries = shared
        .audit
        .list(&AuditQuery {
            workspace: caller.workspace.clone(),
            with_operator_level,
            before: query.before,
            limit: page(query.limit),
        })
        .await
        .map_err(ApiError::from)?;
    ok(&json!({"entries": entries.iter().map(AuditEntryDto::from).collect::<Vec<_>>()}))
}
