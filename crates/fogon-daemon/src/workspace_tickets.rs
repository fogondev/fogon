//! The workspace tickets of a workspace for the desktop (S5, T7.1, D142): the inbox, with each
//! parent's children and its derived state. Scoped to a workspace the way the conversations are
//! (`?workspace=`, `default` when it is left out). A workspace ticket is never sent to work: the
//! desktop only lists and creates them.

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use fogon_core::work::application::{
    ControlPlane, CreateWorkspaceTicket, WorkError, WorkspaceTicketView,
};
use fogon_core::work::domain::{Origin, TicketStatus, WorkspaceName};
use fogon_orchestrator_client::UserClient;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{engine_of, parse, refusal, rfc3339, workspace_of};
use crate::app::{App, Params, failure};
use crate::query::Pairs;

/// The default and the largest page of a list.
const PAGE_DEFAULT: u32 = 100;
const PAGE_MAX: u32 = 200;

/// Where the workspace tickets of one workspace live: the control plane in this process, or the
/// remote orchestrator.
#[async_trait::async_trait]
pub(crate) trait WorkspaceTicketDesk: Send + Sync {
    async fn list(
        &self,
        status: Option<TicketStatus>,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicketView>, WorkError>;

    async fn create(&self, create: CreateWorkspaceTicket)
    -> Result<WorkspaceTicketView, WorkError>;

    /// Whether the orchestrator is another machine: its failures are `502`, not `500`.
    fn remote(&self) -> bool;
}

/// A workspace of the control plane inside this process.
pub(crate) struct LocalWorkspaceTickets {
    plane: ControlPlane,
    workspace: WorkspaceName,
}

impl LocalWorkspaceTickets {
    pub(crate) fn new(plane: ControlPlane, workspace: WorkspaceName) -> Self {
        Self { plane, workspace }
    }
}

#[async_trait::async_trait]
impl WorkspaceTicketDesk for LocalWorkspaceTickets {
    async fn list(
        &self,
        status: Option<TicketStatus>,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicketView>, WorkError> {
        self.plane
            .workspace_tickets_in(&self.workspace, status, limit)
            .await
    }

    async fn create(
        &self,
        create: CreateWorkspaceTicket,
    ) -> Result<WorkspaceTicketView, WorkError> {
        self.plane
            .create_workspace_ticket(&self.workspace, create)
            .await
    }

    fn remote(&self) -> bool {
        false
    }
}

/// A workspace of a remote orchestrator, through the user's token.
pub(crate) struct RemoteWorkspaceTickets(pub(crate) UserClient);

#[async_trait::async_trait]
impl WorkspaceTicketDesk for RemoteWorkspaceTickets {
    async fn list(
        &self,
        status: Option<TicketStatus>,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicketView>, WorkError> {
        self.0.workspace_tickets(status, limit).await
    }

    async fn create(
        &self,
        create: CreateWorkspaceTicket,
    ) -> Result<WorkspaceTicketView, WorkError> {
        self.0.create_workspace_ticket(&create).await
    }

    fn remote(&self) -> bool {
        true
    }
}

/// The routes of the workspace tickets.
pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new().route("/v1/workspace-tickets", get(list).post(create))
}

/// The contract's `WorkspaceTicket`.
fn ticket_json(view: &WorkspaceTicketView) -> Value {
    let ticket = &view.ticket;
    json!({
        "key": ticket.key.to_string(),
        "workspace": ticket.workspace.as_str(),
        "title": ticket.title,
        "description": ticket.description,
        "status": view.status.as_str(),
        "origin": ticket.origin.as_str(),
        "created_by": ticket.creation.as_ref().map(|c| c.agent.as_str()),
        "children": view.children.iter().map(|child| json!({
            "key": child.key.to_string(),
            "project": child.project,
            "title": child.title,
            "status": child.status.as_str(),
        })).collect::<Vec<_>>(),
        "created_at": rfc3339(ticket.created_at),
        "updated_at": rfc3339(ticket.updated_at),
    })
}

fn bad_query(message: &str) -> Response {
    failure(StatusCode::BAD_REQUEST, "invalid_query", message)
}

fn first<'a>(pairs: &'a Pairs, name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

/// The workspace, the desk of it and the query pairs, or the answer.
fn desk_of(app: &App, params: Params) -> Result<(Box<dyn WorkspaceTicketDesk>, Pairs), Response> {
    let engine = engine_of(app)?;
    let pairs = params
        .map(|axum::extract::Query(pairs)| pairs)
        .map_err(|_| bad_query("the query is not valid"))?;
    let workspace = workspace_of(Ok(axum::extract::Query(pairs.clone())))?;
    Ok((engine.workspace_ticket_desk(&workspace), pairs))
}

/// `GET /v1/workspace-tickets`: newest first; `status` (the derived one for a parent) and `limit`.
pub(crate) async fn list(State(app): State<Arc<App>>, params: Params) -> Response {
    let (desk, pairs) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    let Ok(status) = first(&pairs, "status")
        .map(str::parse::<TicketStatus>)
        .transpose()
    else {
        return bad_query("the status filter is not valid");
    };
    let Some(limit) = first(&pairs, "limit").map_or(Some(PAGE_DEFAULT), |text| {
        text.parse::<u32>()
            .ok()
            .filter(|n| (1..=PAGE_MAX).contains(n))
    }) else {
        return bad_query("the limit is not valid");
    };
    match desk.list(status, limit).await {
        Ok(found) => {
            let all: Vec<Value> = found.iter().map(ticket_json).collect();
            Json(json!({"tickets": all})).into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// The body of `POST /v1/workspace-tickets`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    title: String,
    #[serde(default)]
    description: String,
}

/// `POST /v1/workspace-tickets`: a ticket in the workspace's backlog; it never gets a code run.
pub(crate) async fn create(State(app): State<Arc<App>>, params: Params, body: Bytes) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    let request: CreateBody = match parse(&body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    if request.title.trim().is_empty()
        || request.title.chars().count() > 200
        || request.description.chars().count() > 8000
    {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_body",
            "the title is 1 to 200 characters and the description at most 8,000",
        );
    }
    let made = desk
        .create(CreateWorkspaceTicket {
            title: request.title,
            description: request.description,
            origin: Origin::Api,
        })
        .await;
    match made {
        Ok(found) => (StatusCode::CREATED, Json(ticket_json(&found))).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}
