use std::str::FromStr;

use super::error::DomainError;
use super::ids::RunId;

/// The cap of an event's payload.
pub const MAX_EVENT_BYTES: usize = 16 * 1024;
/// Events in one batch.
pub const MAX_BATCH_EVENTS: usize = 256;

/// What an event tells (the stream of a run, decoded by the runtime).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    /// The provider's session id.
    Session,
    /// A message of the agent.
    Text,
    /// A tool the agent called (label and id).
    ToolUse,
    /// A tool's result, cut.
    ToolResult,
    /// Cumulative tokens of the turn.
    Usage,
    /// The guard refused an action.
    Refusal,
    /// A `report_problem`.
    Problem,
    /// What `deliver_result` delivered.
    Result,
    /// A host the sandbox's egress policy refused during the run (S7, T3.6): the payload is JSON,
    /// `{"host", "reason", "count"}`. The runtime adds it after the run, from the launcher.
    EgressBlocked,
}

impl EventKind {
    /// Every kind.
    pub const ALL: [Self; 9] = [
        Self::Session,
        Self::Text,
        Self::ToolUse,
        Self::ToolResult,
        Self::Usage,
        Self::Refusal,
        Self::Problem,
        Self::Result,
        Self::EgressBlocked,
    ];

    /// The name stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Session => "session",
            Self::Text => "text",
            Self::ToolUse => "tool_use",
            Self::ToolResult => "tool_result",
            Self::Usage => "usage",
            Self::Refusal => "refusal",
            Self::Problem => "problem",
            Self::Result => "result",
            Self::EgressBlocked => "egress_blocked",
        }
    }
}

impl FromStr for EventKind {
    type Err = DomainError;

    fn from_str(name: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|kind| kind.as_str() == name)
            .ok_or_else(|| DomainError::Unknown {
                kind: "event kind",
                name: crate::shared::domain::quote(name),
            })
    }
}

/// One event of a run, numbered by the runtime from 1 with no gaps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunEvent {
    /// The run.
    pub run: RunId,
    /// Its place in the run, from 1.
    pub seq: u64,
    /// When it happened, Unix milliseconds.
    pub at: i64,
    /// What it tells.
    pub kind: EventKind,
    /// The bounded payload.
    pub payload: String,
    /// Whether the payload was cut to fit the cap.
    pub truncated: bool,
}

impl RunEvent {
    /// An event; a payload over 16 KiB is cut at a character boundary and marked `truncated`.
    #[must_use]
    pub fn new(run: RunId, seq: u64, at: i64, kind: EventKind, payload: &str) -> Self {
        let truncated = payload.len() > MAX_EVENT_BYTES;
        let mut end = payload.len().min(MAX_EVENT_BYTES);
        while !payload.is_char_boundary(end) {
            end -= 1;
        }
        Self {
            run,
            seq,
            at,
            kind,
            payload: payload[..end].to_owned(),
            truncated,
        }
    }
}

/// What taking a batch decided.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Accepted {
    /// The events to store: the ones past what is already there.
    pub fresh: Vec<RunEvent>,
    /// The last seq stored once `fresh` is, which the runtime may forget up to.
    pub acked_seq: u64,
}

/// Ordered delivery: only the seq after `last_seq` is taken, what is already stored is ignored
/// (so a resend is harmless) and a hole is an error that names the seq to resend from.
///
/// # Errors
/// [`DomainError::BatchTooLarge`] over 256 events, [`DomainError::EventTooLarge`] for a payload
/// over 16 KiB, [`DomainError::SeqGap`] for a hole (its `expected_seq` is `last_seq + 1`, or the
/// seq after the last one taken from this batch).
pub fn accept_events(last_seq: u64, batch: &[RunEvent]) -> Result<Accepted, DomainError> {
    if batch.len() > MAX_BATCH_EVENTS {
        return Err(DomainError::BatchTooLarge);
    }
    if batch
        .iter()
        .any(|event| event.payload.len() > MAX_EVENT_BYTES)
    {
        return Err(DomainError::EventTooLarge);
    }
    let mut acked = last_seq;
    let mut fresh = Vec::new();
    for event in batch {
        if event.seq <= acked {
            continue;
        }
        if event.seq != acked + 1 {
            return Err(DomainError::SeqGap {
                expected_seq: acked + 1,
            });
        }
        acked = event.seq;
        fresh.push(event.clone());
    }
    Ok(Accepted {
        fresh,
        acked_seq: acked,
    })
}
