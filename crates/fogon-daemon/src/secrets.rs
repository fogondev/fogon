//! The secrets of a workspace for the desktop (S6, D143): list them with the runtimes that hold
//! each one and the keyed runtimes that do not (pending), set one and delete one.
//!
//! The value arrives once in the body of a `POST`, over the local connection, and is encrypted
//! here, in `fogond`, by the orchestrator client to the public keys of the runtimes: only
//! ciphertext leaves this process. It is never answered, logged, stored nor put in an error; no
//! type of this module derives `Debug` over it.
//!
//! Local mode has no runtime keys yet, so its routes answer `501 not_supported`.

use std::collections::BTreeSet;
use std::sync::Arc;

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get};
use fogon_core::work::application::WorkError;
use fogon_core::work::application::wire::{RuntimeDto, SecretDto};
use fogon_core::work::domain::{SecretName, SecretScope};
use fogon_orchestrator_client::{UserClient, check_value};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::agents::{engine_of, parse, refusal, rfc3339, workspace_of};
use crate::app::{App, Params, failure};

pub(crate) fn routes() -> Router<Arc<App>> {
    Router::new()
        .route("/v1/secrets", get(list).post(set))
        .route("/v1/secrets/{scope}/{name}", delete(remove))
}

/// The client of the workspace the query names, or the answer.
fn client_of(app: &App, params: Params) -> Result<UserClient, Response> {
    let engine = engine_of(app)?;
    let workspace = workspace_of(params)?;
    engine.secrets(&workspace).ok_or_else(|| {
        failure(
            StatusCode::NOT_IMPLEMENTED,
            "not_supported",
            "secrets need a remote orchestrator: its runtimes hold the keys that open them",
        )
    })
}

/// The contract's `Secret`: `pending` is every runtime that has a public key and no ciphertext
/// of this secret. A runtime without a key is not pending: nothing can be encrypted to it yet.
fn secret_json(secret: &SecretDto, runtimes: &[RuntimeDto]) -> Value {
    let holders: BTreeSet<&str> = secret.runtimes.iter().map(String::as_str).collect();
    let pending: Vec<&str> = runtimes
        .iter()
        .filter(|runtime| runtime.public_key.is_some() && !holders.contains(runtime.name.as_str()))
        .map(|runtime| runtime.name.as_str())
        .collect();
    let (kind, owner) = secret.scope.split_once(':').unwrap_or(("", &secret.scope));
    json!({
        "scope": secret.scope,
        "kind": kind,
        "owner": owner,
        "name": secret.name,
        "runtimes": secret.runtimes,
        "pending": pending,
        "created_at": rfc3339(secret.created_at),
        "updated_at": rfc3339(secret.updated_at),
    })
}

/// `GET /v1/secrets`: every secret of the workspace and its runtimes. Never a value.
pub(crate) async fn list(State(app): State<Arc<App>>, params: Params) -> Response {
    let client = match client_of(&app, params) {
        Ok(client) => client,
        Err(response) => return response,
    };
    let (secrets, runtimes) = tokio::join!(client.secrets(), client.runtimes());
    match (secrets, runtimes) {
        (Ok(secrets), Ok(runtimes)) => {
            let listed: Vec<Value> = secrets
                .iter()
                .map(|secret| secret_json(secret, &runtimes))
                .collect();
            let known: Vec<Value> = runtimes
                .iter()
                .map(|runtime| {
                    json!({
                        "name": runtime.name,
                        "online": runtime.online,
                        "has_key": runtime.public_key.is_some(),
                    })
                })
                .collect();
            Json(json!({"runtimes": known, "secrets": listed})).into_response()
        }
        (Err(error), _) | (_, Err(error)) => refusal(&error, true),
    }
}

/// The body of `POST /v1/secrets`. It has no `Debug`: the value must not reach a log by accident.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SetBody {
    scope: String,
    name: String,
    value: String,
    /// Encrypt only to these runtimes (by name); every runtime with a key when absent.
    runtimes: Option<Vec<String>>,
}

/// `POST /v1/secrets`: sets (or replaces) a secret, encrypted to the runtimes.
pub(crate) async fn set(State(app): State<Arc<App>>, params: Params, body: Bytes) -> Response {
    let client = match client_of(&app, params) {
        Ok(client) => client,
        Err(response) => return response,
    };
    let request: SetBody = match parse(&body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let (scope, name) = match scope_and_name(&request.scope, &request.name) {
        Ok(found) => found,
        Err(response) => return response,
    };
    if let Err(why) = check_value(&request.value) {
        return failure(StatusCode::BAD_REQUEST, "invalid_body", &why);
    }
    let chosen = request.runtimes.as_deref();
    let stored = client
        .set_secret(&scope, &name, &request.value, chosen)
        .await;
    match stored {
        Ok(secret) => match client.runtimes().await {
            Ok(runtimes) => Json(secret_json(&secret, &runtimes)).into_response(),
            Err(error) => refusal(&error, true),
        },
        Err(error) => refusal(&error, true),
    }
}

/// `DELETE /v1/secrets/{scope}/{name}`.
pub(crate) async fn remove(
    State(app): State<Arc<App>>,
    Path((scope, name)): Path<(String, String)>,
    params: Params,
) -> Response {
    let client = match client_of(&app, params) {
        Ok(client) => client,
        Err(response) => return response,
    };
    let (scope, name) = match scope_and_name(&scope, &name) {
        Ok(found) => found,
        Err(response) => return response,
    };
    match client.delete_secret(&scope, &name).await {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(WorkError::NotFound { .. }) => {
            failure(StatusCode::NOT_FOUND, "not_found", "no such secret")
        }
        Err(error) => refusal(&error, true),
    }
}

/// The scope and the name with the CLI's own words when they are not valid.
fn scope_and_name(scope: &str, name: &str) -> Result<(SecretScope, SecretName), Response> {
    let bad = |why: String| failure(StatusCode::BAD_REQUEST, "invalid_name", &why);
    let scope = SecretScope::parse(scope).map_err(|error| bad(error.to_string()))?;
    let name = SecretName::new(name).map_err(|error| bad(error.to_string()))?;
    Ok((scope, name))
}
