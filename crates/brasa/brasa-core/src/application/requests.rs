//! What the use cases take and return.

use serde::{Deserialize, Serialize};

use super::ports::{EvidenceError, StoreError};
use crate::domain::rules::ConsolidationError;
use crate::domain::{AgentId, EntryId, OutcomeId, ProfileId, Rejection, SpaceId, TaskId};

/// A working note an agent writes while it works on a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note {
    /// The memory world.
    pub space: SpaceId,
    /// The agent's profile.
    pub profile: ProfileId,
    /// The agent.
    pub agent: AgentId,
    /// The task.
    pub task: TaskId,
    /// The note.
    pub text: String,
    /// Whether the run has read untrusted text so far.
    pub tainted: bool,
}

/// How a lesson relates to memory the agent was shown.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "entry")]
pub enum LessonLink {
    /// Something new.
    #[default]
    New,
    /// The task confirmed this existing entry.
    Confirms(EntryId),
    /// The task contradicted this existing entry.
    Contradicts(EntryId),
}

/// One lesson from a finished task, with the outcomes of the task that back it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lesson {
    /// The lesson.
    pub text: String,
    /// Outcomes of the task that back it. With none that the task really has, it is dropped.
    pub outcomes: Vec<OutcomeId>,
    /// Its relation to existing memory.
    #[serde(default)]
    pub link: LessonLink,
}

/// An agent closing its part of a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CloseTask {
    /// The memory world.
    pub space: SpaceId,
    /// The agent's profile.
    pub profile: ProfileId,
    /// The agent.
    pub agent: AgentId,
    /// The task.
    pub task: TaskId,
    /// Its reflection, as lessons.
    pub lessons: Vec<Lesson>,
    /// Whether the run read untrusted text.
    pub tainted: bool,
}

/// An agent proposing an entry for a space only a person writes (D146).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Propose {
    /// The memory world the entry would join.
    pub space: SpaceId,
    /// The agent's profile.
    pub profile: ProfileId,
    /// The agent.
    pub agent: AgentId,
    /// The task.
    pub task: TaskId,
    /// The proposed text.
    pub text: String,
    /// Whether the run has read untrusted text. A tainted run cannot propose.
    pub tainted: bool,
}

/// What happened to one lesson.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "fate")]
pub enum LessonFate {
    /// Kept as a new episodic entry.
    Kept {
        /// The entry.
        entry: EntryId,
    },
    /// Added as a confirmation of an existing entry.
    Confirmed {
        /// The entry.
        entry: EntryId,
    },
    /// Sent to quarantine, flagging the entry it contradicts.
    Quarantined {
        /// The contradicted entry.
        entry: EntryId,
    },
    /// Not kept.
    Dropped {
        /// Why.
        reason: String,
    },
}

/// What closing a task did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CloseReport {
    /// Working notes archived.
    pub archived_notes: usize,
    /// One fate per lesson, in order.
    pub lessons: Vec<LessonFate>,
    /// Episodic entries whose life was extended because they were used and the task ended well.
    pub reinforced: Vec<EntryId>,
}

/// An agent merging semantic entries of its profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Consolidate {
    /// The memory world.
    pub space: SpaceId,
    /// The profile.
    pub profile: ProfileId,
    /// The agent.
    pub agent: AgentId,
    /// The entries merged.
    pub replaces: Vec<EntryId>,
    /// The merged text.
    pub text: String,
    /// Whether the run has read untrusted text. A tainted run cannot consolidate.
    pub tainted: bool,
}

/// What a consolidation did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "outcome")]
pub enum Consolidated {
    /// The merged entry replaced the others.
    Applied {
        /// The merged entry.
        entry: EntryId,
    },
    /// Supervised mode: the proposal went to quarantine for a person to compare; memory is
    /// unchanged.
    Recorded,
}

/// An agent searching its profile's memory.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recall {
    /// The memory world.
    pub space: SpaceId,
    /// The agent's profile.
    pub profile: ProfileId,
    /// The task, whose working notes are searched too.
    pub task: Option<TaskId>,
    /// Plain words; empty for the profile's long-term memory and the task's entries.
    pub query: String,
    /// The most entries to return, at most [`Recall::MAX_LIMIT`].
    pub limit: usize,
}

impl Recall {
    /// The largest `limit`.
    pub const MAX_LIMIT: usize = 20;
    /// The longest `query`, in characters.
    pub const MAX_QUERY: usize = 500;
}

/// What a sweep did.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SweepReport {
    /// Episodic entries archived because they expired.
    pub expired: Vec<EntryId>,
    /// Entries promoted to semantic memory.
    pub promoted: Vec<EntryId>,
    /// In supervised mode: entries that would have been promoted.
    pub would_promote: Vec<EntryId>,
    /// Profiles whose semantic memory is full: promotion waits for a consolidation.
    pub needs_consolidation: Vec<ProfileId>,
}

/// Why a use case failed.
#[derive(Debug, thiserror::Error)]
pub enum BrasaError {
    /// The text was refused.
    #[error(transparent)]
    Rejected(#[from] Rejection),
    /// A limit was reached.
    #[error("limit reached: {0}")]
    Limit(String),
    /// The entry does not exist or is not live.
    #[error("no live entry {0}")]
    NotFound(String),
    /// The request does not make sense.
    #[error("{0}")]
    Invalid(String),
    /// The run read untrusted text, so it may not do this.
    #[error("a run that read untrusted text cannot {0}")]
    Tainted(&'static str),
    /// A consolidation was refused.
    #[error(transparent)]
    Consolidation(#[from] ConsolidationError),
    /// Storage failed.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The outcomes of the task could not be read.
    #[error(transparent)]
    Evidence(#[from] EvidenceError),
}
