//! The conversation routes (S9, D145): talking with an agent, which is not a ticket. A member
//! opens, lists, reads, posts to and closes the conversations of the workspace. Posting only
//! appends to the thread: no ticket is created and no run is queued (the turn is T5.2's), so the
//! write of the provider session id has no route yet: it is runtime-only and will hang off the
//! run of the turn that holds the conversation.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Request, State};
use axum::http::StatusCode;
use fogon_core::work::application::wire::{
    ConversationDto, ConversationMessageDto, OpenConversationBody, PostConversationMessageBody,
    ProposalDto,
};
use fogon_core::work::application::{ConversationFilter, OpenConversation};
use fogon_core::work::domain::{ConversationId, ProposalId};
use serde::Deserialize;
use serde_json::json;

use super::{Paging, Reply, Shared, TEXT_MAX, agent_name, ok, page, with_status};
use crate::caller::{AsUser, Caller, P, Q, json_body};

/// The routes, each in its namespaced form and as the alias of the caller's own workspace.
pub(super) fn routes() -> Router<Arc<Shared>> {
    use axum::routing::{get, post};
    Router::new()
        .route(
            "/v1/conversations",
            get(list_conversations).post(open_conversation),
        )
        .route(
            "/v1/workspaces/{ws}/conversations",
            get(list_conversations).post(open_conversation),
        )
        .route("/v1/conversations/{conversation}", get(get_conversation))
        .route(
            "/v1/workspaces/{ws}/conversations/{conversation}",
            get(get_conversation),
        )
        .route(
            "/v1/conversations/{conversation}/messages",
            post(post_conversation_message).get(list_conversation_messages),
        )
        .route(
            "/v1/workspaces/{ws}/conversations/{conversation}/messages",
            post(post_conversation_message).get(list_conversation_messages),
        )
        .route(
            "/v1/conversations/{conversation}/proposals",
            get(list_proposals),
        )
        .route(
            "/v1/workspaces/{ws}/conversations/{conversation}/proposals",
            get(list_proposals),
        )
        .route(
            "/v1/conversations/{conversation}/proposals/{proposal}/confirm",
            post(confirm_proposal),
        )
        .route(
            "/v1/workspaces/{ws}/conversations/{conversation}/proposals/{proposal}/confirm",
            post(confirm_proposal),
        )
        .route(
            "/v1/conversations/{conversation}/proposals/{proposal}/reject",
            post(reject_proposal),
        )
        .route(
            "/v1/workspaces/{ws}/conversations/{conversation}/proposals/{proposal}/reject",
            post(reject_proposal),
        )
        .route(
            "/v1/conversations/{conversation}/close",
            post(close_conversation),
        )
        .route(
            "/v1/workspaces/{ws}/conversations/{conversation}/close",
            post(close_conversation),
        )
}

#[derive(Debug, Deserialize)]
struct ConversationQuery {
    agent: Option<String>,
    project: Option<String>,
    limit: Option<u32>,
}

async fn list_conversations(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    Q(query): Q<ConversationQuery>,
) -> Reply {
    let filter = ConversationFilter {
        agent: query.agent.as_deref().map(agent_name).transpose()?,
        project: query.project,
    };
    let found = shared
        .plane
        .conversations_in(&caller.workspace, &filter, page(query.limit))
        .await?;
    ok(&json!({"conversations": found.iter().map(ConversationDto::from).collect::<Vec<_>>()}))
}

async fn open_conversation(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    request: Request,
) -> Reply {
    let body: OpenConversationBody = json_body(request, TEXT_MAX).await?;
    let agent = agent_name(&body.agent)?;
    caller.audit_subject(agent.as_str());
    let opened = shared
        .plane
        .open_conversation(
            &caller.workspace,
            OpenConversation {
                agent,
                project: body.project,
                title: body.title,
            },
        )
        .await?;
    with_status(StatusCode::CREATED, &ConversationDto::from(&opened))
}

async fn get_conversation(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(id): P<String>,
) -> Reply {
    let found = shared
        .plane
        .conversation_in(&caller.workspace, &ConversationId::new(id))
        .await?;
    ok(&ConversationDto::from(&found))
}

async fn list_conversation_messages(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(id): P<String>,
    Q(paging): Q<Paging>,
) -> Reply {
    let after = u32::try_from(paging.after.unwrap_or(0)).unwrap_or(u32::MAX);
    let messages = shared
        .plane
        .conversation_messages_in(
            &caller.workspace,
            &ConversationId::new(id),
            after,
            page(paging.limit),
        )
        .await?;
    ok(&json!({"messages": messages.iter().map(ConversationMessageDto::from).collect::<Vec<_>>()}))
}

async fn post_conversation_message(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(id): P<String>,
    request: Request,
) -> Reply {
    let body: PostConversationMessageBody = json_body(request, TEXT_MAX).await?;
    let stored = shared
        .plane
        .post_conversation_message(&caller.workspace, &ConversationId::new(id), &body.text)
        .await?;
    with_status(StatusCode::CREATED, &ConversationMessageDto::from(&stored))
}

async fn close_conversation(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(id): P<String>,
) -> Reply {
    let closed = shared
        .plane
        .close_conversation(&caller.workspace, &ConversationId::new(id))
        .await?;
    ok(&ConversationDto::from(&closed))
}

async fn list_proposals(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(id): P<String>,
) -> Reply {
    let views = shared
        .plane
        .proposals_in(&caller.workspace, &ConversationId::new(id))
        .await?;
    ok(&json!({"proposals": views.iter().map(ProposalDto::from).collect::<Vec<_>>()}))
}

async fn confirm_proposal(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P((id, proposal)): P<(String, String)>,
) -> Reply {
    caller.audit_subject(&proposal);
    let view = shared
        .plane
        .confirm_proposal(
            &caller.workspace,
            &ConversationId::new(id),
            &ProposalId::new(proposal),
        )
        .await?;
    ok(&ProposalDto::from(&view))
}

async fn reject_proposal(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P((id, proposal)): P<(String, String)>,
) -> Reply {
    caller.audit_subject(&proposal);
    let view = shared
        .plane
        .reject_proposal(
            &caller.workspace,
            &ConversationId::new(id),
            &ProposalId::new(proposal),
        )
        .await?;
    ok(&ProposalDto::from(&view))
}
