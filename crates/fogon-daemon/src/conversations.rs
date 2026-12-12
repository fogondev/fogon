//! The conversations of a workspace for the desktop (S9, D145): list, open, read, post and close.
//! A conversation is not a ticket: posting only appends to its thread (the turn that answers is a
//! later addition). Every route is scoped to a workspace the way `GET /v1/agents` is
//! (`?workspace=`, `default` when it is left out).
//!
//! Nothing here knows where the orchestrator lives: the local control plane and the remote
//! `UserClient` sit behind [`ConversationDesk`].

use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post as post_route};
use fogon_core::work::application::wire::ProposalDto;
use fogon_core::work::application::{
    ControlPlane, ConversationFilter, OpenConversation, WorkError,
};
use fogon_core::work::domain::{
    AgentName, Conversation, ConversationId, ConversationMessage, ProposalId, WorkspaceName,
};
use fogon_orchestrator_client::UserClient;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{engine_of, parse, refusal, rfc3339, workspace_of};
use crate::app::{App, Params, failure};
use crate::query::Pairs;

/// The default and the largest page of a list.
const PAGE_DEFAULT: u32 = 100;
const PAGE_MAX: u32 = 200;

/// Where the conversations of one workspace live: the control plane in this process, or the
/// remote orchestrator.
#[async_trait::async_trait]
pub(crate) trait ConversationDesk: Send + Sync {
    async fn open(&self, request: OpenConversation) -> Result<Conversation, WorkError>;

    async fn list(
        &self,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError>;

    async fn get(&self, id: &ConversationId) -> Result<Conversation, WorkError>;

    async fn messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError>;

    async fn post(&self, id: &ConversationId, text: &str)
    -> Result<ConversationMessage, WorkError>;

    async fn close(&self, id: &ConversationId) -> Result<Conversation, WorkError>;

    /// The ticket proposals of a conversation, oldest first (T5.4).
    async fn proposals(&self, id: &ConversationId) -> Result<Vec<ProposalDto>, WorkError>;

    /// A person confirms (`true`) or rejects (`false`) a proposal.
    async fn decide(
        &self,
        id: &ConversationId,
        proposal: &str,
        confirm: bool,
    ) -> Result<ProposalDto, WorkError>;

    /// Whether the orchestrator is another machine: its failures are `502`, not `500`.
    fn remote(&self) -> bool;
}

/// A workspace of the control plane inside this process.
pub(crate) struct LocalConversations {
    plane: ControlPlane,
    workspace: WorkspaceName,
}

impl LocalConversations {
    pub(crate) fn new(plane: ControlPlane, workspace: WorkspaceName) -> Self {
        Self { plane, workspace }
    }
}

#[async_trait::async_trait]
impl ConversationDesk for LocalConversations {
    async fn open(&self, request: OpenConversation) -> Result<Conversation, WorkError> {
        self.plane.open_conversation(&self.workspace, request).await
    }

    async fn list(
        &self,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError> {
        self.plane
            .conversations_in(&self.workspace, filter, limit)
            .await
    }

    async fn get(&self, id: &ConversationId) -> Result<Conversation, WorkError> {
        self.plane.conversation_in(&self.workspace, id).await
    }

    async fn messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError> {
        self.plane
            .conversation_messages_in(&self.workspace, id, after, limit)
            .await
    }

    async fn post(
        &self,
        id: &ConversationId,
        text: &str,
    ) -> Result<ConversationMessage, WorkError> {
        self.plane
            .post_conversation_message(&self.workspace, id, text)
            .await
    }

    async fn close(&self, id: &ConversationId) -> Result<Conversation, WorkError> {
        self.plane.close_conversation(&self.workspace, id).await
    }

    async fn proposals(&self, id: &ConversationId) -> Result<Vec<ProposalDto>, WorkError> {
        Ok(self
            .plane
            .proposals_in(&self.workspace, id)
            .await?
            .iter()
            .map(ProposalDto::from)
            .collect())
    }

    async fn decide(
        &self,
        id: &ConversationId,
        proposal: &str,
        confirm: bool,
    ) -> Result<ProposalDto, WorkError> {
        let proposal = ProposalId::new(proposal);
        let view = if confirm {
            self.plane
                .confirm_proposal(&self.workspace, id, &proposal)
                .await?
        } else {
            self.plane
                .reject_proposal(&self.workspace, id, &proposal)
                .await?
        };
        Ok(ProposalDto::from(&view))
    }

    fn remote(&self) -> bool {
        false
    }
}

/// A workspace of a remote orchestrator, through the user's token.
pub(crate) struct RemoteConversations(pub(crate) UserClient);

#[async_trait::async_trait]
impl ConversationDesk for RemoteConversations {
    async fn open(&self, request: OpenConversation) -> Result<Conversation, WorkError> {
        self.0.open_conversation(&request).await
    }

    async fn list(
        &self,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError> {
        self.0.conversations(filter, limit).await
    }

    async fn get(&self, id: &ConversationId) -> Result<Conversation, WorkError> {
        self.0.conversation(id).await
    }

    async fn messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError> {
        self.0.conversation_messages(id, after, limit).await
    }

    async fn post(
        &self,
        id: &ConversationId,
        text: &str,
    ) -> Result<ConversationMessage, WorkError> {
        self.0.post_conversation_message(id, text).await
    }

    async fn close(&self, id: &ConversationId) -> Result<Conversation, WorkError> {
        self.0.close_conversation(id).await
    }

    async fn proposals(&self, id: &ConversationId) -> Result<Vec<ProposalDto>, WorkError> {
        self.0.conversation_proposals(id).await
    }

    async fn decide(
        &self,
        id: &ConversationId,
        proposal: &str,
        confirm: bool,
    ) -> Result<ProposalDto, WorkError> {
        if confirm {
            self.0.confirm_proposal(id, proposal).await
        } else {
            self.0.reject_proposal(id, proposal).await
        }
    }

    fn remote(&self) -> bool {
        true
    }
}

/// The routes of the conversations.
pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/conversations", get(list).post(open))
        .route("/v1/conversations/{conversation}", get(get_one))
        .route(
            "/v1/conversations/{conversation}/messages",
            get(messages).post(post),
        )
        .route("/v1/conversations/{conversation}/close", post_route(close))
        .route("/v1/conversations/{conversation}/proposals", get(proposals))
        .route(
            "/v1/conversations/{conversation}/proposals/{proposal}/confirm",
            post_route(confirm),
        )
        .route(
            "/v1/conversations/{conversation}/proposals/{proposal}/reject",
            post_route(reject),
        )
}

/// The contract's `Conversation`: the provider session stays inside the orchestrator.
fn conversation_json(conversation: &Conversation) -> Value {
    json!({
        "id": conversation.id.as_str(),
        "workspace": conversation.workspace.as_str(),
        "agent": conversation.agent.as_str(),
        "project": conversation.project,
        "title": conversation.title,
        "status": conversation.status.as_str(),
        "agent_deleted": conversation.agent_deleted,
        "spent_tokens": conversation.spent_tokens,
        "budget_tokens": conversation.budget_tokens,
        "created_at": rfc3339(conversation.created_at),
        "updated_at": rfc3339(conversation.updated_at),
    })
}

fn message_json(message: &ConversationMessage) -> Value {
    json!({
        "seq": message.seq,
        "author": message.author.as_str(),
        "text": message.text,
        "created_at": rfc3339(message.at),
    })
}

fn first<'a>(pairs: &'a Pairs, name: &str) -> Option<&'a str> {
    pairs
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.as_str())
}

fn bad_query(message: &str) -> Response {
    failure(StatusCode::BAD_REQUEST, "invalid_query", message)
}

/// The decoded query, or the `400`.
fn pairs_of(params: Params) -> Result<Pairs, Response> {
    params
        .map(|axum::extract::Query(pairs)| pairs)
        .map_err(|_| bad_query("the query is not valid"))
}

fn limit_of(pairs: &Pairs) -> Result<u32, Response> {
    first(pairs, "limit").map_or(Ok(PAGE_DEFAULT), |text| {
        text.parse::<u32>()
            .ok()
            .filter(|n| (1..=PAGE_MAX).contains(n))
            .ok_or_else(|| bad_query("the limit is not valid"))
    })
}

fn after_of(pairs: &Pairs) -> Result<u32, Response> {
    first(pairs, "after").map_or(Ok(0), |text| {
        text.parse::<u32>()
            .map_err(|_| bad_query("the after value is not valid"))
    })
}

/// The workspace, the desk of it and the query pairs, or the answer.
fn desk_of(app: &App, params: Params) -> Result<(Box<dyn ConversationDesk>, Pairs), Response> {
    let engine = engine_of(app)?;
    let pairs = pairs_of(params)?;
    let workspace = workspace_of(Ok(axum::extract::Query(pairs.clone())))?;
    Ok((engine.conversation_desk(&workspace), pairs))
}

/// `GET /v1/conversations`: the most recently updated first; `agent`, `project` and `limit`.
pub(crate) async fn list(State(app): State<Arc<App>>, params: Params) -> Response {
    let (desk, pairs) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    let filter = match filter_of(&pairs) {
        Ok(filter) => filter,
        Err(response) => return response,
    };
    let limit = match limit_of(&pairs) {
        Ok(limit) => limit,
        Err(response) => return response,
    };
    match desk.list(&filter, limit).await {
        Ok(found) => {
            let all: Vec<Value> = found.iter().map(conversation_json).collect();
            Json(json!({"conversations": all})).into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

fn filter_of(pairs: &Pairs) -> Result<ConversationFilter, Response> {
    let agent = first(pairs, "agent")
        .map(|text| AgentName::new(text).map_err(|_| bad_query("the agent filter is not valid")))
        .transpose()?;
    let project = first(pairs, "project").map(str::to_owned);
    Ok(ConversationFilter { agent, project })
}

/// The body of `POST /v1/conversations`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OpenBody {
    agent: String,
    project: Option<String>,
    title: Option<String>,
}

/// `POST /v1/conversations`: opens one; it creates no ticket.
pub(crate) async fn open(State(app): State<Arc<App>>, params: Params, body: Bytes) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    let request: OpenBody = match parse(&body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let Ok(agent) = AgentName::new(&request.agent) else {
        return failure(
            StatusCode::BAD_REQUEST,
            "invalid_name",
            "the agent's name is not valid",
        );
    };
    let opened = desk
        .open(OpenConversation {
            agent,
            project: request.project,
            title: request.title,
        })
        .await;
    match opened {
        Ok(found) => (StatusCode::CREATED, Json(conversation_json(&found))).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `GET /v1/conversations/{conversation}`.
pub(crate) async fn get_one(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    params: Params,
) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    match desk.get(&ConversationId::new(id)).await {
        Ok(found) => Json(conversation_json(&found)).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `GET /v1/conversations/{conversation}/messages`: the thread after `after`, in order.
pub(crate) async fn messages(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    params: Params,
) -> Response {
    let (desk, pairs) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    let (after, limit) = match (after_of(&pairs), limit_of(&pairs)) {
        (Ok(after), Ok(limit)) => (after, limit),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    match desk.messages(&ConversationId::new(id), after, limit).await {
        Ok(found) => {
            let all: Vec<Value> = found.iter().map(message_json).collect();
            Json(json!({"messages": all})).into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// The body of `POST /v1/conversations/{conversation}/messages`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PostBody {
    text: String,
}

/// `POST /v1/conversations/{conversation}/messages`: appends a human message.
pub(crate) async fn post(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    params: Params,
    body: Bytes,
) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    let request: PostBody = match parse(&body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    match desk.post(&ConversationId::new(id), &request.text).await {
        Ok(stored) => (StatusCode::CREATED, Json(message_json(&stored))).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `POST /v1/conversations/{conversation}/close`.
pub(crate) async fn close(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    params: Params,
) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    match desk.close(&ConversationId::new(id)).await {
        Ok(found) => Json(conversation_json(&found)).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// The contract's `Proposal`: the orchestrator's, with RFC 3339 times.
fn proposal_json(proposal: &ProposalDto) -> Value {
    let mut value = json!({
        "id": proposal.id,
        "conversation": proposal.conversation,
        "status": proposal.status,
        "ticket": proposal.ticket,
        "children": proposal.children,
        "tickets": proposal.tickets,
        "created_at": rfc3339(proposal.created_at),
    });
    if let Some(at) = proposal.decided_at {
        value["decided_at"] = json!(rfc3339(at));
    }
    value
}

/// `GET /v1/conversations/{conversation}/proposals`: oldest first.
pub(crate) async fn proposals(
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    params: Params,
) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    match desk.proposals(&ConversationId::new(id)).await {
        Ok(found) => {
            let all: Vec<Value> = found.iter().map(proposal_json).collect();
            Json(json!({"proposals": all})).into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

async fn decide(
    app: Arc<App>,
    id: String,
    proposal: String,
    params: Params,
    confirm: bool,
) -> Response {
    let (desk, _) = match desk_of(&app, params) {
        Ok(found) => found,
        Err(response) => return response,
    };
    match desk
        .decide(&ConversationId::new(id), &proposal, confirm)
        .await
    {
        Ok(found) => Json(proposal_json(&found)).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `POST /v1/conversations/{conversation}/proposals/{proposal}/confirm`.
pub(crate) async fn confirm(
    State(app): State<Arc<App>>,
    Path((id, proposal)): Path<(String, String)>,
    params: Params,
) -> Response {
    decide(app, id, proposal, params, true).await
}

/// `POST /v1/conversations/{conversation}/proposals/{proposal}/reject`.
pub(crate) async fn reject(
    State(app): State<Arc<App>>,
    Path((id, proposal)): Path<(String, String)>,
    params: Params,
) -> Response {
    decide(app, id, proposal, params, false).await
}
