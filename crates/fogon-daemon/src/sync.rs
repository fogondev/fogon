//! `GET /v1/sync/plan` and `POST /v1/sync` (part SY1, D95): the sync use case `fogon sync` runs,
//! behind the human's confirmation of the plan's fingerprint.
//!
//! Planning, the fingerprint, the delete rule and the apply belong to `fogon-core`; this module
//! only turns them into answers, applies one change of the projects at a time and takes what the
//! sync created into every part that read the factory ([`App::reload`]). The orchestrator is the
//! daemon's own connection (the one the collector and the chat use).

use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fogon_core::factory::application::{OrchestratorError, SyncError, SyncPlan};
use fogon_core::factory::domain::{ChangeAction, SyncChange};
use serde_json::{Value, json};

use crate::app::{App, failure, setup_required};

/// The plan as the contract's `SyncPlan`.
fn plan_json(plan: &SyncPlan) -> Value {
    json!({
        "fingerprint": plan.fingerprint,
        "empty": plan.changes.is_empty(),
        "changes": plan.changes.iter().map(|change| json!({
            "action": change.action.id(),
            "kind": change.kind.id(),
            "target": change.subject,
            "detail": change.detail(),
        })).collect::<Vec<_>>(),
        "blockers": plan.blockers,
        "warnings": plan.warnings,
    })
}

/// An applied change as the contract's `SyncChange`.
fn applied_json(change: &SyncChange) -> Value {
    let action = match change.action {
        ChangeAction::Created => "create",
        ChangeAction::Deleted => "delete",
        _ => "update",
    };
    json!({"action": action, "kind": change.kind.id(), "target": change.subject})
}

/// One line for a failure: the orchestrator's own words are not passed on, only what happened.
fn describe(error: &SyncError) -> String {
    match error {
        SyncError::Orchestrator(
            OrchestratorError::Unreachable(_) | OrchestratorError::UnexpectedResponse(_),
        ) => "the orchestrator could not be reached or answered something unexpected".to_owned(),
        SyncError::State(_) => "the state could not be used".to_owned(),
        other => other.to_string(),
    }
}

/// The answer to a sync that did not run.
fn refusal(error: &SyncError) -> Response {
    match error {
        SyncError::Orchestrator(_) => failure(
            StatusCode::BAD_GATEWAY,
            "orchestrator_unavailable",
            &describe(error),
        ),
        SyncError::Blocked(_) => failure(
            StatusCode::CONFLICT,
            "refused",
            "the plan has blockers: fix them and read the plan again",
        ),
        SyncError::DeletesNotConfirmed(count) => failure(
            StatusCode::CONFLICT,
            "not_allowed",
            &format!("the plan deletes or archives {count} things: send confirm_deletes true"),
        ),
        SyncError::State(_) | SyncError::Config(_) | SyncError::Pack(_) | SyncError::Adopt(_) => {
            failure(
                StatusCode::INTERNAL_SERVER_ERROR,
                "internal",
                "the sync could not be planned",
            )
        }
        SyncError::FingerprintMismatch { .. } => failure(
            StatusCode::CONFLICT,
            "conflict",
            "the plan changed since it was reviewed",
        ),
    }
}

/// `GET /v1/sync/plan`.
pub(crate) async fn plan(State(app): State<Arc<App>>) -> Response {
    let (Some(engine), Some(factory)) = (&app.engine, app.factory()) else {
        return setup_required();
    };
    match engine.sync_plan(&factory).await {
        Ok(plan) => Json(plan_json(&plan)).into_response(),
        Err(error) => refusal(&error),
    }
}

fn invalid_body() -> Response {
    failure(
        StatusCode::BAD_REQUEST,
        "invalid_body",
        "the body must be an object with a 'fingerprint' of 16 lowercase hex digits and, optionally, a boolean 'confirm_deletes'",
    )
}

/// `{fingerprint, confirm_deletes?}` and nothing else.
fn parse(body: &Bytes) -> Result<(String, bool), Response> {
    let Ok(Value::Object(members)) = serde_json::from_slice::<Value>(body) else {
        return Err(invalid_body());
    };
    if members
        .keys()
        .any(|key| key != "fingerprint" && key != "confirm_deletes")
    {
        return Err(invalid_body());
    }
    let Some(Value::String(fingerprint)) = members.get("fingerprint") else {
        return Err(invalid_body());
    };
    let hex = fingerprint.len() == 16
        && fingerprint
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    let confirm = match members.get("confirm_deletes") {
        None => false,
        Some(Value::Bool(confirm)) => *confirm,
        Some(_) => return Err(invalid_body()),
    };
    if hex {
        Ok((fingerprint.clone(), confirm))
    } else {
        Err(invalid_body())
    }
}

/// `POST /v1/sync`. One change of the projects at a time, the sync's included: a second apply
/// waits, re-plans and, its fingerprint no longer being the plan's, gets the new plan.
pub(crate) async fn apply(State(app): State<Arc<App>>, body: Bytes) -> Response {
    let Some(engine) = &app.engine else {
        return setup_required();
    };
    let (fingerprint, confirm) = match parse(&body) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    let _one_change = app.projects_lock.lock().await;
    // After the lock: a change that ran while this waited is in the factory.
    let Some(factory) = app.factory() else {
        return setup_required();
    };
    match engine.sync_apply(&factory, &fingerprint, confirm).await {
        Ok(report) => {
            if !report.changes.is_empty() {
                // What the sync created is in the chat roster and the board from now on. A reload
                // that fails leaves the factory as it was, which the sync did not change.
                let reloading = app.clone();
                let _ = tokio::task::spawn_blocking(move || reloading.reload()).await;
                app.announce_kitchen().await;
            }
            Json(json!({
                "applied": report.changes.iter().map(applied_json).collect::<Vec<_>>(),
                "failed": report.failure.iter()
                    .map(|error| json!({"message": describe(error)}))
                    .collect::<Vec<_>>(),
            }))
            .into_response()
        }
        Err(SyncError::FingerprintMismatch { .. }) => match engine.sync_plan(&factory).await {
            Ok(current) => {
                let body = json!({"error": {
                    "code": "conflict",
                    "message": "the plan changed since it was reviewed: review the current one",
                    "details": {"plan": plan_json(&current)},
                }});
                (StatusCode::CONFLICT, Json(body)).into_response()
            }
            Err(error) => refusal(&error),
        },
        Err(error) => refusal(&error),
    }
}
