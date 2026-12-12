//! The trigger routes (S13, D159, T8.1): an administrator configures which events wake which
//! agent, and the GitHub webhook that carries them. The webhook has no bearer token: its caller is
//! GitHub, and what it proves itself with is the HMAC-SHA-256 of the body under the trigger's own
//! secret (`X-Hub-Signature-256`). A delivery that fails the check, or names a trigger that does not
//! exist, gets the same `401` and changes nothing.

use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, StatusCode};
use fogon_core::work::application::wire::{AppliedTriggerDto, PutTriggerBody, TriggerDto};
use fogon_core::work::application::{Fired, TriggerService};
use fogon_core::work::domain::{TriggerName, WorkspaceName};
use serde_json::{Value, json};

use super::{BODY_MAX, Reply, Shared, no_content, ok, with_status};
use crate::caller::{AsAdmin, AsUser, Caller, P, json_body};
use crate::crypto::{github_signature_matches, webhook_secret};
use crate::error::ApiError;
use crate::webhook::github_event;

/// The largest webhook body taken, in bytes. GitHub sends up to 25 MiB, but the events a trigger
/// reads are a few KiB: a bigger delivery is refused instead of buffered.
pub(super) const WEBHOOK_MAX: usize = 1024 * 1024;

/// The routes, each management route in its namespaced form and as the alias of the caller's own
/// workspace; the webhook only namespaced, because its caller has no workspace.
pub(super) fn routes() -> Router<Arc<Shared>> {
    use axum::routing::{get, post};
    Router::new()
        .route("/v1/triggers", get(list_triggers))
        .route("/v1/workspaces/{ws}/triggers", get(list_triggers))
        .route(
            "/v1/triggers/{name}",
            get(get_trigger).put(put_trigger).delete(delete_trigger),
        )
        .route(
            "/v1/workspaces/{ws}/triggers/{name}",
            get(get_trigger).put(put_trigger).delete(delete_trigger),
        )
        .route("/v1/triggers/{name}/secret", post(rotate_secret))
        .route(
            "/v1/workspaces/{ws}/triggers/{name}/secret",
            post(rotate_secret),
        )
        .route(
            "/v1/workspaces/{ws}/triggers/{name}/github",
            post(github_webhook),
        )
}

fn service(shared: &Shared) -> Result<&TriggerService, ApiError> {
    shared.triggers.as_ref().ok_or_else(|| {
        ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            "triggers_unavailable",
            "this orchestrator keeps no triggers",
        )
    })
}

async fn list_triggers(State(shared): State<Arc<Shared>>, caller: Caller<AsUser>) -> Reply {
    let all = service(&shared)?.list(&caller.workspace).await?;
    ok(&json!({"triggers": all.iter().map(TriggerDto::from).collect::<Vec<_>>()}))
}

async fn get_trigger(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsUser>,
    P(name): P<String>,
) -> Reply {
    let name = TriggerName::new(&name)?;
    match service(&shared)?.get(&caller.workspace, &name).await? {
        Some(found) => ok(&TriggerDto::from(&found)),
        None => Err(ApiError::not_found()),
    }
}

async fn put_trigger(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(name): P<String>,
    request: Request,
) -> Reply {
    let service = service(&shared)?;
    let name = TriggerName::new(&name)?;
    caller.audit_subject(name.as_str());
    let body: PutTriggerBody = json_body(request, BODY_MAX).await?;
    let trigger = body.into_trigger(caller.workspace.clone(), name.as_str(), service.now_ms())?;
    let applied = service.apply(trigger, &webhook_secret()).await?;
    let status = if applied.secret.is_some() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    with_status(
        status,
        &AppliedTriggerDto {
            trigger: TriggerDto::from(&applied.trigger),
            secret: applied.secret,
        },
    )
}

async fn delete_trigger(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(name): P<String>,
) -> Reply {
    let name = TriggerName::new(&name)?;
    service(&shared)?.delete(&caller.workspace, &name).await?;
    no_content()
}

/// A new secret for the trigger's webhook, shown once; the old one stops working at once.
async fn rotate_secret(
    State(shared): State<Arc<Shared>>,
    caller: Caller<AsAdmin>,
    P(name): P<String>,
) -> Reply {
    let name = TriggerName::new(&name)?;
    let secret = webhook_secret();
    service(&shared)?
        .rotate(&caller.workspace, &name, &secret)
        .await?;
    ok(&json!({"secret": secret}))
}

fn refused() -> ApiError {
    ApiError::new(
        StatusCode::UNAUTHORIZED,
        "invalid_signature",
        "the signature is missing or wrong, or there is no such trigger",
    )
}

fn header<'a>(headers: &'a HeaderMap, name: &str) -> &'a str {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

/// A delivery of GitHub. The signature is checked before the body is parsed and before anything is
/// written; an unknown trigger and a wrong signature answer alike so the route does not say which
/// trigger names exist.
async fn github_webhook(
    State(shared): State<Arc<Shared>>,
    Path((workspace, name)): Path<(String, String)>,
    request: Request,
) -> Reply {
    let service = service(&shared)?;
    let (Ok(workspace), Ok(name)) = (WorkspaceName::new(&workspace), TriggerName::new(&name))
    else {
        return Err(refused());
    };
    let (parts, body) = request.into_parts();
    let signature = header(&parts.headers, "x-hub-signature-256");
    let secret = service.webhook_secret(&workspace, &name).await?;
    let Some(secret) = secret.filter(|_| !signature.is_empty()) else {
        return Err(refused());
    };
    let declared = header(&parts.headers, "content-length")
        .parse::<usize>()
        .ok();
    if declared.is_some_and(|length| length > WEBHOOK_MAX) {
        return Err(ApiError::too_large());
    }
    let bytes = axum::body::to_bytes(body, WEBHOOK_MAX)
        .await
        .map_err(|_| ApiError::too_large())?;
    if !github_signature_matches(&secret, &bytes, signature) {
        return Err(refused());
    }
    let kind = header(&parts.headers, "x-github-event");
    if kind == "ping" {
        return ok(&json!({"status": "pong"}));
    }
    let payload: Value =
        serde_json::from_slice(&bytes).map_err(|_| ApiError::invalid("the body is not JSON"))?;
    let delivery = header(&parts.headers, "x-github-delivery");
    let ignored = || with_status(StatusCode::ACCEPTED, &json!({"status": "ignored"}));
    let Some(event) = github_event(kind, delivery, &payload) else {
        return ignored();
    };
    match service.fire(&workspace, &name, &event).await? {
        Fired::Ignored => ignored(),
        Fired::Created(posted) => with_status(
            StatusCode::CREATED,
            &json!({
                "status": "created",
                "ticket": posted.ticket.key.to_string(),
                "run": posted.run.as_ref().map(|run| run.id.as_str()),
            }),
        ),
        Fired::Replayed(id) => {
            let ticket = shared.plane.ticket_by_id(&id).await?;
            ok(&json!({"status": "replayed", "ticket": ticket.key.to_string()}))
        }
    }
}
