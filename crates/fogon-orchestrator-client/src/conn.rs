//! One connection to an orchestrator: the HTTP rules of the client (https except loopback, no
//! redirects, certificates always verified, the token only in a sensitive header, bodies capped)
//! and the translation of every answer into the [`WorkError`] the ports speak.

use std::fmt;
use std::sync::Once;
use std::time::Duration;

use fogon_core::shared::domain::quote;
use fogon_core::work::application::WorkError;
use fogon_core::work::domain::DomainError;
use reqwest::header::{AUTHORIZATION, HeaderValue};
use reqwest::{Client, Method, Response, StatusCode, redirect};
use serde::Serialize;
use serde::de::DeserializeOwned;

use crate::config::{ConfigError, UrlProblem, bearer, parse_base_url};

/// The biggest answer the client reads.
const MAX_BODY_BYTES: usize = 8 * 1024 * 1024;
/// The longest a server's error text is kept.
const MAX_MESSAGE_CHARS: usize = 200;

/// Connect and request timeouts. A claim waits longer: the long-poll's cap plus a margin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// Time allowed to establish the connection.
    pub connect: Duration,
    /// Time allowed for an ordinary request.
    pub request: Duration,
    /// Time allowed for a claim (the long-poll).
    pub claim: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            connect: Duration::from_secs(5),
            request: Duration::from_secs(15),
            claim: Duration::from_secs(40),
        }
    }
}

/// The error context of a call: what a failure names.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Subject<'a> {
    /// The run the call is about (for `lease_lost`).
    pub(crate) run: Option<&'a str>,
}

/// How long one call may take.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Wait {
    Request,
    Claim,
    /// No total limit (a stream).
    Open,
}

#[derive(Clone)]
pub(crate) struct Connection {
    client: Client,
    base_url: String,
    authorization: HeaderValue,
    timeouts: Timeouts,
}

impl fmt::Debug for Connection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Connection")
            .field("base_url", &self.base_url)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

fn install_crypto_provider() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // Err only when another provider is already installed, which is fine. `ring` is the
        // provider approved in ADR 0002 (no `aws-lc-rs`).
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

impl Connection {
    pub(crate) fn new(
        base_url: &str,
        token: &str,
        timeouts: Timeouts,
    ) -> Result<Self, ConfigError> {
        let base_url = parse_base_url(base_url).map_err(ConfigError::InvalidUrl)?;
        let authorization = bearer(token).ok_or(ConfigError::InvalidToken)?;
        install_crypto_provider();
        let mut builder = Client::builder()
            .redirect(redirect::Policy::none())
            .connect_timeout(timeouts.connect);
        if base_url.starts_with("http://") {
            // Loopback only: an environment proxy must never see the token in clear.
            builder = builder.no_proxy();
        }
        let client = builder.build().map_err(|_| ConfigError::Client)?;
        Ok(Self {
            client,
            base_url,
            authorization,
            timeouts,
        })
    }

    /// Sends one request and returns the answer when it is a success (`2xx`).
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn send<B: Serialize + Sync>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
        wait: Wait,
        subject: Subject<'_>,
    ) -> Result<Response, WorkError> {
        self.send_with(method, path, body, wait, subject, None)
            .await
    }

    /// Like [`send`](Self::send) with one more header.
    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn send_with<B: Serialize + Sync>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
        wait: Wait,
        subject: Subject<'_>,
        header: Option<(&'static str, &str)>,
    ) -> Result<Response, WorkError> {
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base_url))
            .header(AUTHORIZATION, self.authorization.clone())
            .header("fogon-protocol", "1");
        if let Some((name, value)) = header {
            request = request.header(name, value);
        }
        request = match wait {
            Wait::Request => request.timeout(self.timeouts.request),
            Wait::Claim => request.timeout(self.timeouts.claim),
            Wait::Open => request,
        };
        if let Some(body) = body {
            let bytes = serde_json::to_vec(body)
                .map_err(|_| WorkError::Unavailable("the request cannot be encoded".to_owned()))?;
            request = request
                .header(reqwest::header::CONTENT_TYPE, "application/json")
                .body(bytes);
        }
        let response = request.send().await.map_err(|error| reach(&error))?;
        if response.status().is_success() {
            return Ok(response);
        }
        let status = response.status();
        let bytes = read_capped(response).await.unwrap_or_default();
        Err(failure(status, &bytes, subject))
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) async fn json<T: DeserializeOwned, B: Serialize + Sync>(
        &self,
        method: Method,
        path: &str,
        body: Option<&B>,
        wait: Wait,
        subject: Subject<'_>,
    ) -> Result<T, WorkError> {
        let response = self.send(method, path, body, wait, subject).await?;
        let bytes = read_capped(response).await?;
        serde_json::from_slice(&bytes).map_err(|_| {
            WorkError::Unavailable("the orchestrator sent an unreadable answer".to_owned())
        })
    }
}

/// What a transport failure says, without the URL (it could hold a secret) or the token.
fn reach(error: &reqwest::Error) -> WorkError {
    let reason = if error.is_timeout() {
        "timed out"
    } else if error.is_connect() {
        "connection failed"
    } else if error.is_redirect() {
        "redirected (never followed)"
    } else {
        "request failed"
    };
    WorkError::Unavailable(format!("the orchestrator cannot be reached: {reason}"))
}

/// Reads a body up to the cap while it arrives.
pub(crate) async fn read_capped(mut response: Response) -> Result<Vec<u8>, WorkError> {
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|e| reach(&e))? {
        if bytes.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(WorkError::Unavailable("the answer is too large".to_owned()));
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

/// The server's error as the ports speak it.
fn failure(status: StatusCode, body: &[u8], subject: Subject<'_>) -> WorkError {
    let parsed: serde_json::Value = serde_json::from_slice(body).unwrap_or_default();
    let error = &parsed["error"];
    let code = error["code"].as_str().unwrap_or("");
    let message: String = error["message"]
        .as_str()
        .unwrap_or("no message")
        .chars()
        .take(MAX_MESSAGE_CHARS)
        .collect();
    let message = quote(&message);
    match (status.as_u16(), code) {
        (409, "lease_lost") => WorkError::LeaseLost {
            run: subject.run.unwrap_or("").to_owned(),
        },
        (409, "seq_gap") => match error["expected_seq"].as_u64() {
            Some(expected_seq) => DomainError::SeqGap { expected_seq }.into(),
            None => WorkError::Unavailable("the orchestrator sent an unreadable answer".to_owned()),
        },
        (409, "budget_exhausted") => match (
            error["spent_tokens"].as_u64(),
            error["budget_tokens"].as_u64(),
        ) {
            (Some(spent), Some(budget)) => DomainError::BudgetExhausted { spent, budget }.into(),
            _ => WorkError::Conflict(format!("{code}: {message}")),
        },
        (409, "agent_deleted") => DomainError::AgentDeleted.into(),
        (404, _) => WorkError::NotFound {
            kind: not_found_kind(error["message"].as_str().unwrap_or("")),
            id: String::new(),
        },
        (400, "invalid_key") => DomainError::InvalidKey(message).into(),
        (400, "empty_message") => DomainError::EmptyMessage.into(),
        (400, "message_too_long") => DomainError::MessageTooLong.into(),
        (413, "batch_too_large") => DomainError::BatchTooLarge.into(),
        (413, "event_too_large") => DomainError::EventTooLarge.into(),
        (409 | 400 | 413, _) => WorkError::Conflict(format!("{code}: {message}")),
        (403, _) => WorkError::Forbidden(format!("the orchestrator refused the action ({code})")),
        (401, _) => WorkError::Unavailable(format!("the orchestrator refused the token ({code})")),
        (426, _) => {
            WorkError::Unavailable("the orchestrator does not speak this protocol".to_owned())
        }
        _ => WorkError::Unavailable(format!("the orchestrator answered {status}")),
    }
}

fn not_found_kind(message: &str) -> &'static str {
    ["ticket", "run", "project", "token", "agent", "template"]
        .into_iter()
        .find(|kind| message.starts_with(kind))
        .unwrap_or("resource")
}

/// The URL problem of a base URL, for callers that validate before building a client.
///
/// # Errors
/// [`UrlProblem`] when the URL is not usable. It never contains the URL.
pub fn normalize_base_url(raw: &str) -> Result<String, UrlProblem> {
    parse_base_url(raw)
}
