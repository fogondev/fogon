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
use fogon_core::factory::application::{ApplyReport, DeclAction, SyncError, SyncPlan};
use serde_json::{Value, json};

use crate::app::{App, failure, setup_required};

/// The plan as the contract's `SyncPlan`: agents first, then projects, then assignments, in the
/// order apply runs them (D139).
pub(crate) fn plan_json(plan: &SyncPlan) -> Value {
    let entry = |change: &fogon_core::factory::application::AgentChange| {
        json!({
            "action": contract_action(change.action),
            "kind": change.kind,
            "target": change.subject,
            "detail": change.detail(),
        })
    };
    let of_kind = |kind: &'static str| {
        plan.agent_changes
            .iter()
            .filter(move |change| (change.kind == "agent") == (kind == "agent"))
            .map(entry)
    };
    let projects = plan.changes.iter().map(|change| {
        json!({
            "action": change.action.id(),
            "kind": "project",
            "target": change.subject,
            "detail": change.detail(),
        })
    });
    json!({
        "fingerprint": plan.fingerprint,
        "empty": plan.is_empty(),
        "changes": of_kind("agent").chain(projects).chain(of_kind("assignment")).collect::<Vec<_>>(),
        "blockers": plan.blockers,
        "warnings": plan.warnings,
        "notes": plan.notes,
    })
}

/// The contract knows `create` and `update`: an assignment is a creation, a new default an update.
fn contract_action(action: DeclAction) -> &'static str {
    match action {
        DeclAction::Create | DeclAction::Assign => "create",
        DeclAction::Update | DeclAction::SetDefault | DeclAction::Unassign => "update",
    }
}

/// An applied change as the contract's `SyncChange`.
fn applied_json((action, kind, subject): &(DeclAction, &'static str, String)) -> Value {
    json!({"action": contract_action(*action), "kind": kind, "target": subject})
}

/// The answer to an apply: what was applied, in order, and why it stopped.
pub(crate) fn report_json(report: &ApplyReport) -> Value {
    json!({
        "applied": report.applied.iter().map(applied_json).collect::<Vec<_>>(),
        "failed": report.failure.iter()
            .map(|error| json!({"message": describe(error)}))
            .collect::<Vec<_>>(),
    })
}

/// One line for a failure: the orchestrator's own words are not passed on, only what happened.
fn describe(error: &SyncError) -> String {
    match error {
        SyncError::Target(_) => {
            "the orchestrator could not be reached or refused the change".to_owned()
        }
        other => other.to_string(),
    }
}

/// The answer to a sync that did not run.
fn refusal(error: &SyncError) -> Response {
    match error {
        SyncError::Target(_) => failure(
            StatusCode::BAD_GATEWAY,
            "orchestrator_unavailable",
            &describe(error),
        ),
        SyncError::Blocked(_) => failure(
            StatusCode::CONFLICT,
            "refused",
            "the plan has blockers: fix them and read the plan again",
        ),
        SyncError::Config(_) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the sync could not be planned",
        ),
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
        "the body must be an object with only a 'fingerprint' of 16 lowercase hex digits",
    )
}

/// `{fingerprint}` and nothing else.
fn parse(body: &Bytes) -> Result<String, Response> {
    let Ok(Value::Object(members)) = serde_json::from_slice::<Value>(body) else {
        return Err(invalid_body());
    };
    if members.len() != 1 {
        return Err(invalid_body());
    }
    let Some(Value::String(fingerprint)) = members.get("fingerprint") else {
        return Err(invalid_body());
    };
    let hex = fingerprint.len() == 16
        && fingerprint
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    if hex {
        Ok(fingerprint.clone())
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
    let fingerprint = match parse(&body) {
        Ok(parsed) => parsed,
        Err(response) => return response,
    };
    let _one_change = app.projects_lock.lock().await;
    // After the lock: a change that ran while this waited is in the factory.
    let Some(factory) = app.factory() else {
        return setup_required();
    };
    match engine.sync_apply(&factory, &fingerprint).await {
        Ok(report) => {
            engine.refresh_projects().await;
            if !report.is_empty() {
                // What the sync created is in the chat roster and the board from now on. A reload
                // that fails leaves the factory as it was, which the sync did not change.
                let reloading = app.clone();
                let _ = tokio::task::spawn_blocking(move || reloading.reload()).await;
                app.announce_kitchen().await;
            }
            Json(report_json(&report)).into_response()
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
