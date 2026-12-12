//! The proposals for the memory of an agent (S10, D146): what an agent proposes with
//! `scope: agent` waits here until a person approves or rejects it. Approving is the only way
//! into an agent space.
//!
//! The memory lives with the orchestrator. With a remote one the proposals are on its own
//! machine, and these routes say so (`501 not_supported`) instead of showing an empty list.

use std::sync::Arc;

use axum::Json;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fogon_brasa::{MemoryReview, PendingProposal, ReviewError};
use fogon_core::work::domain::{AgentName, WorkspaceName};
use serde_json::{Value, json};

use crate::agents::{AgentDesk, workspace_of};
use crate::app::{App, Params, failure};
use crate::engine::Engine;

fn rfc3339(seconds: i64) -> Option<String> {
    fogon_core::shared::domain::format_rfc3339(seconds.saturating_mul(1000))
}

fn json_of(agent: &str, proposal: &PendingProposal) -> Value {
    json!({
        "id": proposal.id,
        "agent": agent,
        "text": proposal.text,
        "ticket": proposal.ticket,
        "created_at": rfc3339(proposal.created_at),
    })
}

fn not_found(what: &str) -> Response {
    failure(
        StatusCode::NOT_FOUND,
        "not_found",
        &format!("no such {what}"),
    )
}

fn refusal(error: &ReviewError) -> Response {
    match error {
        ReviewError::NotFound => not_found("proposal"),
        ReviewError::Invalid(why) => failure(StatusCode::BAD_REQUEST, "invalid_name", why),
        ReviewError::Unavailable(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the memory could not be read",
        ),
    }
}

/// What a route needs: the workspace, the agent (which must exist there) and the review port.
struct Target {
    workspace: WorkspaceName,
    agent: AgentName,
    review: Arc<dyn MemoryReview>,
}

async fn target(app: &App, agent: &str, params: Params) -> Result<Target, Response> {
    let engine: &Arc<Engine> = app.engine.as_ref().ok_or_else(crate::app::setup_required)?;
    let workspace = workspace_of(params)?;
    let agent = AgentName::new(agent).map_err(|_| not_found("agent"))?;
    let desk = engine.agent_desk(&workspace);
    let review = desk.memory().ok_or_else(|| {
        failure(
            StatusCode::NOT_IMPLEMENTED,
            "not_supported",
            "the memory of the agents is kept on the orchestrator's own machine",
        )
    })?;
    if !agent_exists(&*desk, &agent).await? {
        return Err(not_found("agent"));
    }
    Ok(Target {
        workspace,
        agent,
        review,
    })
}

async fn agent_exists(desk: &dyn AgentDesk, name: &AgentName) -> Result<bool, Response> {
    let agents = desk.target().agents().await.map_err(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the state could not be read",
        )
    })?;
    Ok(agents.iter().any(|agent| &agent.name == name))
}

/// `GET /v1/agents/{agent}/memory/proposals`: what the agent proposed for its memory, oldest first.
pub(crate) async fn list(
    State(app): State<Arc<App>>,
    Path(agent): Path<String>,
    params: Params,
) -> Response {
    let target = match target(&app, &agent, params).await {
        Ok(target) => target,
        Err(response) => return response,
    };
    match target
        .review
        .pending(target.workspace.as_str(), target.agent.as_str())
        .await
    {
        Ok(found) => {
            let proposals: Vec<Value> = found
                .iter()
                .map(|proposal| json_of(target.agent.as_str(), proposal))
                .collect();
            Json(json!({"proposals": proposals})).into_response()
        }
        Err(error) => refusal(&error),
    }
}

/// `POST /v1/agents/{agent}/memory/proposals/{id}/approve`.
pub(crate) async fn approve(
    State(app): State<Arc<App>>,
    Path((agent, id)): Path<(String, String)>,
    params: Params,
) -> Response {
    decide(&app, &agent, &id, params, true).await
}

/// `POST /v1/agents/{agent}/memory/proposals/{id}/reject`.
pub(crate) async fn reject(
    State(app): State<Arc<App>>,
    Path((agent, id)): Path<(String, String)>,
    params: Params,
) -> Response {
    decide(&app, &agent, &id, params, false).await
}

async fn decide(app: &App, agent: &str, id: &str, params: Params, approve: bool) -> Response {
    let target = match target(app, agent, params).await {
        Ok(target) => target,
        Err(response) => return response,
    };
    let Ok(id) = id.parse::<i64>() else {
        return not_found("proposal");
    };
    let (workspace, agent) = (target.workspace.as_str(), target.agent.as_str());
    let result = if approve {
        target.review.approve(workspace, agent, id).await
    } else {
        target.review.reject(workspace, agent, id).await
    };
    match result {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(error) => refusal(&error),
    }
}
