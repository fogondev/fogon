//! The ports the approval cards need: where a run's guard refusals come from, and where the
//! cards are kept.

use std::fmt;

use async_trait::async_trait;

use super::domain::Kind;
use crate::factory::application::StateError;
use crate::factory::domain::{RemoteId, StateScope};
use crate::line::application::LineError;

/// A tool result that may be the guard's refusal, with the `command` of the `Bash` call it
/// answers. Both texts are held for the check and never stored, logged or returned.
pub struct GuardRefusal {
    /// Sequence number of the result inside the run.
    pub seq: u64,
    /// The result's text (the adapter keeps only one that starts like the guard's line).
    pub output: String,
    /// The `command` of the `Bash` call with the same call id, up to 16 KiB.
    pub command: String,
}

impl fmt::Debug for GuardRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GuardRefusal")
            .field("seq", &self.seq)
            .finish_non_exhaustive()
    }
}

/// What reading one run's messages for refusals gave.
#[derive(Debug, Default)]
pub struct RefusalRead {
    /// The sequence number of the last message read, to read from there next time.
    pub last_seq: Option<u64>,
    /// The results that start like the guard's line, in sequence order.
    pub refusals: Vec<GuardRefusal>,
}

/// Port to where a run's messages live (`fogon-multica`): the guard's refusals of a run, with the
/// command each one answers. Read only.
#[async_trait]
pub trait RefusalSource: Send + Sync {
    /// The refusal candidates of `run` among its messages with a sequence number greater than
    /// `after`, each paired with its `Bash` call by call id.
    ///
    /// # Errors
    /// [`LineError::NotFound`] when the orchestrator does not show the run; [`LineError::Failed`]
    /// for anything else.
    async fn guard_refusals(&self, run: &RemoteId, after: u64) -> Result<RefusalRead, LineError>;
}

/// Where a card stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Waiting for the human.
    Open,
    /// "Always allow" was chosen; the rule is in `factory.yaml`.
    Allowed,
    /// The human hid it.
    Dismissed,
}

impl Status {
    /// The word the API and the store use.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Allowed => "allowed",
            Self::Dismissed => "dismissed",
        }
    }

    /// Reads [`Status::id`] back.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "open" => Some(Self::Open),
            "allowed" => Some(Self::Allowed),
            "dismissed" => Some(Self::Dismissed),
            _ => None,
        }
    }
}

/// A verified refusal, ready to become a card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRefusal {
    /// The agent of the run.
    pub station: String,
    /// The agent's role id.
    pub role: String,
    /// The issue key of the run, when known.
    pub issue: Option<String>,
    /// The run.
    pub run: String,
    /// What it is about.
    pub kind: Kind,
    /// The validated subject; `None` for a structural refusal.
    pub subject: Option<String>,
    /// Whether the human may allow it.
    pub allowable: bool,
    /// When it happened, Unix milliseconds.
    pub at: i64,
}

/// A card as kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredCard {
    /// The card's UUID.
    pub id: String,
    /// The agent of the run.
    pub station: String,
    /// The agent's role id.
    pub role: String,
    /// The issue key of the run, when known.
    pub issue: Option<String>,
    /// The run of the last refusal.
    pub run: String,
    /// What it is about.
    pub kind: Kind,
    /// The validated subject.
    pub subject: Option<String>,
    /// Whether the human may allow it.
    pub allowable: bool,
    /// Refusals of the same station, kind and subject that day.
    pub count: u32,
    /// The last refusal, Unix milliseconds.
    pub refused_at: i64,
    /// Where it stands.
    pub status: Status,
    /// When it was allowed or dismissed.
    pub decided_at: Option<i64>,
    /// When the human said the reinstall ran.
    pub installed_at: Option<i64>,
}

/// What recording a refusal did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The card of the day, new or not.
    pub card: StoredCard,
    /// It was created by this refusal.
    pub created: bool,
}

/// Port to where the cards are kept (`fogon-sqlite`).
#[async_trait]
pub trait ApprovalStore: Send + Sync {
    /// Adds the refusal to the card of its (station, kind, subject) that started at or after
    /// `day_start`, or creates one. With `count` false a repeat does not change the count (the
    /// first read after a restart sees what was counted before).
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn record_refusal(
        &self,
        scope: &StateScope,
        refusal: &NewRefusal,
        day_start: i64,
        count: bool,
    ) -> Result<Recorded, StateError>;

    /// The cards of `status` (all when `None`), newest refusal first.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be read.
    async fn cards(
        &self,
        scope: &StateScope,
        status: Option<Status>,
    ) -> Result<Vec<StoredCard>, StateError>;

    /// One card.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be read.
    async fn card(&self, scope: &StateScope, id: &str) -> Result<Option<StoredCard>, StateError>;

    /// Moves an open card to `to` at `at`; `false` when the card is not open (nothing changes).
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn decide_card(
        &self,
        scope: &StateScope,
        id: &str,
        to: Status,
        at: i64,
    ) -> Result<bool, StateError>;

    /// Records that the human ran the reinstall, for an allowed card that was not marked yet;
    /// `false` when the card is not allowed (nothing changes). Marking twice keeps the first time.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn mark_installed(
        &self,
        scope: &StateScope,
        id: &str,
        at: i64,
    ) -> Result<bool, StateError>;
}
