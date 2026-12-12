//! The runtime's side: registering, and [`RuntimeLink`] over HTTP.

use std::fmt;

use async_trait::async_trait;
use fogon_core::work::application::wire::{
    ClaimBody, CompletionDto, EventDto, EventsAckDto, EventsBatchDto, HeartbeatDto, PutKeyBody,
    RegisterBody, RegisteredDto, RunDto, RunSecretDto, TaskDto,
};
use fogon_core::work::application::{Completion, EventsAck, HeartbeatReply, RunTask, WorkError};
use fogon_core::work::domain::{ClaimRequest, Run, RunEvent, RunId, RunSecret};
use fogon_core::work::runtime::{RuntimeLink, ToolCall, ToolReply};
use reqwest::Method;
use reqwest::StatusCode;
use serde_json::{Value, json};

use crate::config::ConfigError;
use crate::conn::{Connection, Subject, Timeouts, Wait, read_capped};

/// A batch of events stays under this many bytes of JSON, so it fits the server's 1 MiB cap.
const BATCH_BYTES: usize = 900 * 1024;

/// What registering gave back besides the client.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// The runtime's id.
    pub runtime_id: String,
    /// Its name.
    pub name: String,
    /// The token of the runtime, shown once: keep it (the keychain or a `0600` file).
    pub token: Secret,
    /// How long a lease lasts.
    pub lease_ttl_ms: i64,
    /// How often to send a heartbeat.
    pub heartbeat_ms: i64,
    /// The longest a claim waits.
    pub long_poll_max_ms: u64,
}

/// A secret that never prints.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// The secret itself, for the one place that stores it.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// What a runtime says about itself when it registers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeSpec {
    /// Its name.
    pub name: String,
    /// Its labels.
    pub labels: Vec<String>,
    /// Its providers.
    pub providers: Vec<String>,
    /// Its launchers.
    pub launchers: Vec<String>,
    /// How many runs at once.
    pub capacity: u32,
    /// Its public `age` key (S6): what clients encrypt its secrets to.
    pub public_key: Option<String>,
}

/// The [`RuntimeLink`] of a runtime that is not in the orchestrator's process: it only ever calls
/// out, and the control plane answers for the runs that runtime holds.
#[derive(Debug)]
pub struct RuntimeClient {
    conn: Connection,
}

impl RuntimeClient {
    /// A link with the token a registration gave (or a stored one).
    ///
    /// # Errors
    /// [`ConfigError`] for a URL that is not https (loopback http is fine) or a token that cannot
    /// be sent.
    pub fn new(base_url: &str, runtime_token: &str) -> Result<Self, ConfigError> {
        Self::with_timeouts(base_url, runtime_token, Timeouts::default())
    }

    /// Like [`new`](Self::new) with explicit timeouts (tests use short ones).
    ///
    /// # Errors
    /// As [`new`](Self::new).
    pub fn with_timeouts(
        base_url: &str,
        runtime_token: &str,
        timeouts: Timeouts,
    ) -> Result<Self, ConfigError> {
        Ok(Self {
            conn: Connection::new(base_url, runtime_token, timeouts)?,
        })
    }

    /// Trades a one-time registration token for a runtime: registers `spec` and returns the link
    /// (already using the new token) with what the orchestrator answered.
    ///
    /// # Errors
    /// [`ConfigError`] for a bad URL or token; [`WorkError::Conflict`] when the name is taken;
    /// [`WorkError::Unavailable`] when the registration token is refused or the server cannot be
    /// reached.
    pub async fn register(
        base_url: &str,
        registration_token: &str,
        spec: &RuntimeSpec,
        timeouts: Timeouts,
    ) -> Result<(Self, Registration), RegisterError> {
        let conn = Connection::new(base_url, registration_token, timeouts)?;
        let body = RegisterBody {
            name: spec.name.clone(),
            labels: spec.labels.clone(),
            providers: spec.providers.clone(),
            launchers: spec.launchers.clone(),
            capacity: spec.capacity,
            public_key: spec.public_key.clone(),
        };
        let done: RegisteredDto = conn
            .json(
                Method::POST,
                "/v1/runtimes/register",
                Some(&body),
                Wait::Request,
                Subject::default(),
            )
            .await?;
        let client = Self::with_timeouts(base_url, &done.token, timeouts)?;
        let registration = Registration {
            runtime_id: done.runtime_id.clone(),
            name: done.name.clone(),
            token: Secret(done.token.clone()),
            lease_ttl_ms: done.lease_ttl_ms,
            heartbeat_ms: done.heartbeat_ms,
            long_poll_max_ms: done.long_poll_max_ms,
        };
        Ok((client, registration))
    }

    /// Gives the orchestrator the runtime's public `age` key (S6): for a runtime that registered
    /// without one, or that has a new one. Secrets made for an older key stop opening.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the server cannot be reached or refuses the token or the
    /// key.
    pub async fn put_key(&self, public_key: &str) -> Result<(), WorkError> {
        self.conn
            .send(
                Method::PUT,
                "/v1/runtime/key",
                Some(&PutKeyBody {
                    public_key: public_key.to_owned(),
                }),
                Wait::Request,
                Subject::default(),
            )
            .await
            .map(|_| ())
    }

    /// The runtime leaves: its token stops working and the runs it holds go back.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the server cannot be reached or refuses the token.
    pub async fn deregister(&self) -> Result<(), WorkError> {
        self.conn
            .send(
                Method::DELETE,
                "/v1/runtime",
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await
            .map(|_| ())
    }
}

/// Why registering failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum RegisterError {
    /// The configuration is not usable.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// The server refused or could not be reached.
    #[error(transparent)]
    Work(#[from] WorkError),
}

fn subject(run: &RunId) -> Subject<'_> {
    Subject {
        run: Some(run.as_str()),
    }
}

/// Splits a batch so each request fits the server's body cap.
fn chunks(events: &[EventDto]) -> Vec<Vec<EventDto>> {
    let mut chunks: Vec<Vec<EventDto>> = Vec::new();
    let mut size = 0;
    for event in events {
        let weight = event.payload.len() + 128;
        if chunks.is_empty() || size + weight > BATCH_BYTES {
            chunks.push(Vec::new());
            size = 0;
        }
        size += weight;
        if let Some(last) = chunks.last_mut() {
            last.push(event.clone());
        }
    }
    chunks
}

#[async_trait]
impl RuntimeLink for RuntimeClient {
    async fn claim(&self, request: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        let body = ClaimBody::from(request);
        let response = self
            .conn
            .send(
                Method::POST,
                "/v1/runtime/claim",
                Some(&body),
                Wait::Claim,
                Subject::default(),
            )
            .await?;
        if response.status() == StatusCode::NO_CONTENT {
            return Ok(None);
        }
        let bytes = read_capped(response).await?;
        let task: TaskDto = serde_json::from_slice(&bytes).map_err(|_| {
            WorkError::Unavailable("the orchestrator sent an unreadable task".to_owned())
        })?;
        Ok(Some(RunTask::try_from(task)?))
    }

    async fn heartbeat(&self) -> Result<HeartbeatReply, WorkError> {
        let reply: HeartbeatDto = self
            .conn
            .json(
                Method::POST,
                "/v1/runtime/heartbeat",
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await?;
        Ok(reply.into())
    }

    async fn start(&self, run: &RunId) -> Result<Run, WorkError> {
        let dto: RunDto = self
            .conn
            .json(
                Method::POST,
                &format!("/v1/runs/{run}/start"),
                None::<&()>,
                Wait::Request,
                subject(run),
            )
            .await?;
        Ok(Run::try_from(dto)?)
    }

    async fn events(&self, run: &RunId, batch: &[RunEvent]) -> Result<EventsAck, WorkError> {
        let dtos: Vec<EventDto> = batch.iter().map(EventDto::from).collect();
        let mut last = EventsAck {
            acked_seq: batch.first().map_or(0, |e| e.seq.saturating_sub(1)),
            cancel: false,
        };
        for events in chunks(&dtos) {
            let ack: EventsAckDto = self
                .conn
                .json(
                    Method::POST,
                    &format!("/v1/runs/{run}/events"),
                    Some(&EventsBatchDto { events }),
                    Wait::Request,
                    subject(run),
                )
                .await?;
            let cancel = last.cancel || ack.cancel;
            last = EventsAck::from(ack);
            last.cancel = cancel;
        }
        Ok(last)
    }

    async fn tool(&self, run: &RunId, call: &ToolCall) -> Result<ToolReply, WorkError> {
        // The agent's arguments are JSON text; a text that is not JSON travels as a string.
        let arguments: Value = serde_json::from_str(&call.arguments)
            .unwrap_or_else(|_| Value::String(call.arguments.clone()));
        let reply: Value = self
            .conn
            .json(
                Method::POST,
                &format!("/v1/runs/{run}/tools/{}", call.tool),
                Some(&json!({"arguments": arguments})),
                Wait::Request,
                subject(run),
            )
            .await?;
        match (reply["content"].as_str(), reply["is_error"].as_bool()) {
            (Some(content), Some(is_error)) => Ok(ToolReply {
                content: content.to_owned(),
                is_error,
            }),
            _ => Err(WorkError::Unavailable(
                "the orchestrator sent an unreadable tool reply".to_owned(),
            )),
        }
    }

    async fn secrets(&self, run: &RunId) -> Result<Vec<RunSecret>, WorkError> {
        let reply: Value = self
            .conn
            .json(
                Method::GET,
                &format!("/v1/runs/{run}/secrets"),
                None::<&()>,
                Wait::Request,
                subject(run),
            )
            .await?;
        let unreadable =
            || WorkError::Unavailable("the orchestrator sent unreadable secrets".to_owned());
        let list: Vec<RunSecretDto> =
            serde_json::from_value(reply["secrets"].clone()).map_err(|_| unreadable())?;
        list.into_iter()
            .map(|dto| RunSecret::try_from(dto).map_err(|_| unreadable()))
            .collect()
    }

    async fn complete(&self, run: &RunId, completion: Completion) -> Result<Run, WorkError> {
        let dto: RunDto = self
            .conn
            .json(
                Method::POST,
                &format!("/v1/runs/{run}/complete"),
                Some(&CompletionDto::from(&completion)),
                Wait::Request,
                subject(run),
            )
            .await?;
        Ok(Run::try_from(dto)?)
    }
}
