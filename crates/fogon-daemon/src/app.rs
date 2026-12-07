//! The HTTP application: the request checks every request goes through, the error model and the
//! routes of part C1 (`GET /v1/health`, `GET /v1/kitchen`).

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::extract::{Query, Request, State};
use axum::http::header::{
    ACCESS_CONTROL_ALLOW_HEADERS, ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
    ACCESS_CONTROL_MAX_AGE, AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, HOST, ORIGIN, VARY,
    WWW_AUTHENTICATE,
};
use axum::http::{HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::engine::{Engine, ServiceError};

/// The contract version this daemon implements (`info.version` of `fogond.yaml`).
pub(crate) const CONTRACT_VERSION: &str = "1.0.0";

/// The origins of the desktop app's webview.
const APP_ORIGINS: [&str; 3] = [
    "tauri://localhost",
    "http://tauri.localhost",
    "https://tauri.localhost",
];

/// The largest body of a `POST`.
const MAX_BODY: usize = 16 * 1024;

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
    /// `GET /v1/kitchen` body; `None` in setup mode.
    pub(crate) kitchen: Option<Value>,
    /// The collector and the board; `None` in setup mode.
    pub(crate) engine: Option<Arc<Engine>>,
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

async fn kitchen(State(app): State<Arc<App>>) -> Response {
    match &app.kitchen {
        Some(body) => Json(body.clone()).into_response(),
        None => failure(
            StatusCode::CONFLICT,
            "setup_required",
            "there is no factory.yaml yet: finish the setup first",
        ),
    }
}

/// An error response in the contract's shape.
fn failure(status: StatusCode, code: &str, message: &str) -> Response {
    let body = json!({"error": {"code": code, "message": message}});
    (status, Json(body)).into_response()
}

/// The checks of "Request checks", in order, then the headers every response carries.
async fn envelope(State(app): State<Arc<App>>, request: Request, next: Next) -> Response {
    let origin = request
        .headers()
        .get(ORIGIN)
        .map(|value| value.to_str().unwrap_or("\u{0}").to_owned());
    let mut response = check(&app, request, origin.as_deref(), next).await;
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
    let (parts, body) = request.into_parts();
    match to_bytes(body, MAX_BODY).await {
        Ok(bytes) => {
            next.run(Request::from_parts(parts, Body::from(bytes)))
                .await
        }
        Err(_) => failure(
            StatusCode::PAYLOAD_TOO_LARGE,
            "payload_too_large",
            "the body is larger than 16 KiB",
        ),
    }
}

fn preflight() -> Response {
    let mut response = StatusCode::NO_CONTENT.into_response();
    let headers = response.headers_mut();
    headers.insert(
        ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_tokens_of_any_length() {
        assert!(same(b"abc", b"abc"));
        assert!(!same(b"abc", b"xyz"));
        assert!(!same(b"abc", b"abcd"));
        assert!(!same(b"", b"a"));
    }
}
