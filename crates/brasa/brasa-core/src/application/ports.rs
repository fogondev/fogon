//! The ports: what Brasa needs from the outside world.
//!
//! - [`MemoryStore`]: where entries, the archive, the event log and quarantine live.
//!   `brasa-sqlite` implements it.
//! - [`EvidenceProvider`]: the verifiable outcomes of a task. The host implements it (in Fogón:
//!   gate verdicts, CI, QA and merges).
//! - [`ContextSource`]: extra context for packs (in Fogón: the task brief, the decisions index).
//! - [`Clock`]: the time, so tests control it.

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::domain::{
    AgentId, ArchiveReason, Archived, ContextItem, ContextRequest, Entry, EntryId, Event,
    EventKind, Evidence, NewEntry, NewEvent, Outcome, ProfileId, SpaceId, TaskId, Tier, Timestamp,
};

/// A storage failure. The text is for people; Brasa does not branch on it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("storage failed: {0}")]
pub struct StoreError(pub String);

/// A failure to read the outcomes of a task.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("evidence unavailable: {0}")]
pub struct EvidenceError(pub String);

/// A failure of a context source.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("context source failed: {0}")]
pub struct ContextError(pub String);

/// Which live entries to read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Query {
    /// The memory world.
    pub space: SpaceId,
    /// Only this profile's entries, if set.
    pub profile: Option<ProfileId>,
    /// Only these tiers; empty means all.
    pub tiers: Vec<Tier>,
    /// Only entries written in this task, if set.
    pub task: Option<TaskId>,
    /// Full-text search: when set, only matching entries, best match first.
    pub text: Option<String>,
    /// At most this many.
    pub limit: usize,
}

impl Query {
    /// Every live entry of `space`, up to `limit`.
    #[must_use]
    pub fn space(space: SpaceId, limit: usize) -> Self {
        Self {
            space,
            profile: None,
            tiers: Vec::new(),
            task: None,
            text: None,
            limit,
        }
    }

    /// Only `profile`'s entries.
    #[must_use]
    pub fn profile(mut self, profile: ProfileId) -> Self {
        self.profile = Some(profile);
        self
    }

    /// Only entries of `tiers`.
    #[must_use]
    pub fn tiers(mut self, tiers: &[Tier]) -> Self {
        self.tiers = tiers.to_vec();
        self
    }

    /// Only entries written in `task`.
    #[must_use]
    pub fn task(mut self, task: TaskId) -> Self {
        self.task = Some(task);
        self
    }

    /// Only entries matching `text`, best first.
    #[must_use]
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = Some(text.into());
        self
    }
}

/// Which events to read, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventQuery {
    /// The memory world.
    pub space: SpaceId,
    /// Only events about this entry, if set.
    pub entry: Option<EntryId>,
    /// Only events in this task, if set.
    pub task: Option<TaskId>,
    /// Only these kinds; empty means all.
    pub kinds: Vec<EventKind>,
    /// At most this many.
    pub limit: usize,
}

/// A candidate kept out of memory: a contradiction, or a lesson a person should look at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quarantined {
    /// The memory world.
    pub space: SpaceId,
    /// Who it would teach.
    pub profile: ProfileId,
    /// The text.
    pub text: String,
    /// The task it came from.
    pub task: Option<TaskId>,
    /// The entry it is about, for a contradiction.
    pub about: Option<EntryId>,
    /// The outcomes it cites.
    pub evidence: Vec<Evidence>,
    /// Why it is here.
    pub reason: String,
    /// When.
    pub at: Timestamp,
}

/// A proposal for a space's memory that waits for a person (D146): nothing of it is memory
/// until a person approves it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewProposal {
    /// The memory world it would join.
    pub space: SpaceId,
    /// The profile it would teach.
    pub profile: ProfileId,
    /// The agent that wrote it.
    pub agent: AgentId,
    /// The task it came from.
    pub task: Option<TaskId>,
    /// The text.
    pub text: String,
    /// When.
    pub at: Timestamp,
}

/// A [`NewProposal`] with its identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    /// Increasing, never reused inside a store.
    pub id: i64,
    /// The proposal.
    #[serde(flatten)]
    pub proposal: NewProposal,
}

/// Where Brasa's memory lives.
///
/// Live entries, archived entries, events and quarantine are separate: agents read live entries
/// only, through [`MemoryStore::find`] and [`MemoryStore::get`].
#[async_trait]
pub trait MemoryStore: Send + Sync {
    /// Store a new live entry and return it with its identity.
    async fn insert(&self, entry: NewEntry) -> Result<Entry, StoreError>;

    /// The live entry `id` of `space`, if any. Archived entries are not returned.
    async fn get(&self, space: &SpaceId, id: &EntryId) -> Result<Option<Entry>, StoreError>;

    /// Live entries matching `query`: best match first with a text search, newest first without.
    async fn find(&self, query: &Query) -> Result<Vec<Entry>, StoreError>;

    /// Save the changed fields of a live entry: tier, evidence, provenance, `updated_at`,
    /// `valid_until`, `pinned` and `contradictions`. Text and identity never change.
    async fn update(&self, entry: &Entry) -> Result<(), StoreError>;

    /// Move a live entry to the archive.
    async fn archive(
        &self,
        space: &SpaceId,
        id: &EntryId,
        reason: ArchiveReason,
        at: Timestamp,
    ) -> Result<(), StoreError>;

    /// Archived entries of `space` (and `profile`, if set), most recently archived first.
    async fn archived(
        &self,
        space: &SpaceId,
        profile: Option<&ProfileId>,
        limit: usize,
    ) -> Result<Vec<Archived>, StoreError>;

    /// Append an event and return its position in the log.
    async fn record(&self, event: NewEvent) -> Result<i64, StoreError>;

    /// Append an event unless the log already has one with the same space, kind, task and
    /// actor, as one atomic step: of two concurrent calls, only one records. Returns the new
    /// position, or `None` when such an event existed.
    async fn record_once(&self, event: NewEvent) -> Result<Option<i64>, StoreError>;

    /// Events matching `query`, newest first.
    async fn events(&self, query: &EventQuery) -> Result<Vec<Event>, StoreError>;

    /// Put a candidate in quarantine.
    async fn quarantine(&self, candidate: Quarantined) -> Result<(), StoreError>;

    /// Quarantined candidates of `space`, newest first.
    async fn quarantined(
        &self,
        space: &SpaceId,
        limit: usize,
    ) -> Result<Vec<Quarantined>, StoreError>;

    /// Keep a proposal for a person to decide.
    async fn add_proposal(&self, proposal: NewProposal) -> Result<Proposal, StoreError>;

    /// The pending proposals of `space`, oldest first.
    async fn proposals(&self, space: &SpaceId, limit: usize) -> Result<Vec<Proposal>, StoreError>;

    /// Removes the pending proposal `id` of `space` and returns it, as one atomic step: of two
    /// concurrent decisions on the same proposal only one gets it.
    async fn take_proposal(&self, space: &SpaceId, id: i64)
    -> Result<Option<Proposal>, StoreError>;
}

/// The verifiable outcomes of tasks, as the host knows them.
#[async_trait]
pub trait EvidenceProvider: Send + Sync {
    /// Every outcome of `task` so far.
    async fn outcomes(&self, task: &TaskId) -> Result<Vec<Outcome>, EvidenceError>;
}

/// A source of context items for packs.
#[async_trait]
pub trait ContextSource: Send + Sync {
    /// The source's name, shown when it fails.
    fn name(&self) -> &str;

    /// Candidate items for `request`. Brasa ranks and budgets them.
    async fn gather(&self, request: &ContextRequest) -> Result<Vec<ContextItem>, ContextError>;
}

/// The time.
pub trait Clock: Send + Sync {
    /// Now.
    fn now(&self) -> Timestamp;
}

/// The system clock.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let seconds = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
        Timestamp::from_unix(seconds)
    }
}

/// An evidence provider that knows no outcomes: every lesson is dropped. For hosts that have
/// not wired one yet, and for tests.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoEvidence;

#[async_trait]
impl EvidenceProvider for NoEvidence {
    async fn outcomes(&self, _task: &TaskId) -> Result<Vec<Outcome>, EvidenceError> {
        Ok(Vec::new())
    }
}
