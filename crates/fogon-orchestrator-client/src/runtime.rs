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
    /// Whether the orchestrator knows the `egress_blocked` event kind (contract 1.15.0), asked once.
    egress_kind: std::sync::Mutex<Option<bool>>,
}

impl RuntimeClient {
    /// Whether the orchestrator takes `egress_blocked` events: it says so in its version, asked
    /// once. One that cannot be asked is taken as older, which is always safe.
    async fn orchestrator_knows_egress(&self) -> bool {
        let kept = *self
            .egress_kind
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(known) = kept {
            return known;
        }
        let answer: Result<Value, WorkError> = self
            .conn
            .json(
                Method::GET,
                "/v1/version",
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await;
        let known = answer
            .ok()
            .and_then(|v| v.get("version")?.as_str().map(knows_egress_kind))
            .unwrap_or(false);
        *self
            .egress_kind
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(known);
        known
    }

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
            egress_kind: std::sync::Mutex::new(None),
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

/// Whether a contract version (`1.15.0`) is at least 1.15.0, the one that added the
/// `egress_blocked` event kind. Anything that is not `major.minor...` is taken as older.
fn knows_egress_kind(version: &str) -> bool {
    let mut parts = version.split('.').map(|part| part.parse::<u64>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor) >= (1, 15),
        _ => false,
    }
}

/// What an orchestrator older than 1.15.0 can store: an `egress_blocked` event becomes a `text`
/// one carrying the same JSON after `egress blocked: `. The seq is untouched, so the order
/// the orchestrator demands holds, and the batch is not refused for an unknown kind.
fn for_older_orchestrator(events: &mut [EventDto]) {
    for event in events.iter_mut().filter(|e| e.kind == "egress_blocked") {
        "text".clone_into(&mut event.kind);
        event.payload = format!("egress blocked: {}", event.payload);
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
        let mut dtos: Vec<EventDto> = batch.iter().map(EventDto::from).collect();
        if dtos.iter().any(|e| e.kind == "egress_blocked")
            && !self.orchestrator_knows_egress().await
        {
            for_older_orchestrator(&mut dtos);
        }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn event(seq: u64, kind: &str, payload: &str) -> EventDto {
        EventDto {
            run: None,
            seq,
            at: 1,
            kind: kind.to_owned(),
            payload: payload.to_owned(),
            truncated: false,
        }
    }

    #[test]
    fn the_egress_kind_is_known_from_contract_1_15_0() {
        for newer in ["1.15.0", "1.15.3", "1.16.0", "2.0.0", "1.100.0"] {
            assert!(knows_egress_kind(newer), "{newer}");
        }
        for older in ["1.14.0", "1.13.9", "0.99.0", "", "garbage", "1"] {
            assert!(!knows_egress_kind(older), "{older}");
        }
    }

    #[test]
    fn an_older_orchestrator_gets_text_in_place_of_an_egress_event_with_its_seq_kept() {
        let mut batch = vec![
            event(5, "text", "hi"),
            event(
                6,
                "egress_blocked",
                r#"{"host":"x.example","reason":"r","count":2}"#,
            ),
        ];
        for_older_orchestrator(&mut batch);
        assert_eq!(batch[0], event(5, "text", "hi"));
        assert_eq!(batch[1].seq, 6);
        assert_eq!(batch[1].kind, "text");
        assert_eq!(
            batch[1].payload,
            r#"egress blocked: {"host":"x.example","reason":"r","count":2}"#
        );
    }
}
