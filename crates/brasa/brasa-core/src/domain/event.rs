//! The event log: an append-only record of every change, for audit, history and rollback.

use serde::{Deserialize, Serialize};

use super::{EntryId, SpaceId, TaskId, Timestamp};

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// An entry was written.
    Written,
    /// A text was refused by validation or a limit.
    Rejected,
    /// An entry gained a confirmation.
    Confirmed,
    /// An entry's life was extended because it was used in a task that ended well.
    Reinforced,
    /// An outcome contradicted an entry.
    Contradicted,
    /// A candidate went to quarantine.
    Quarantined,
    /// An entry was promoted to semantic memory.
    Promoted,
    /// In supervised mode: an entry would have been promoted.
    WouldPromote,
    /// Entries were merged into one.
    Consolidated,
    /// In supervised mode: entries would have been merged.
    WouldConsolidate,
    /// An entry was archived by a rule.
    Archived,
    /// A person asked to forget an entry.
    Forgotten,
    /// A person pinned an entry.
    Pinned,
    /// A person unpinned an entry.
    Unpinned,
    /// An entry was put in a context pack or returned by a search.
    Served,
    /// An agent closed its part of a task.
    Closed,
    /// An agent proposed an entry for a person to approve.
    Proposed,
    /// A person approved a proposal: it became an entry.
    Approved,
    /// A person rejected a proposal: it was discarded.
    Declined,
}

impl EventKind {
    const ALL: [Self; 19] = [
        Self::Written,
        Self::Rejected,
        Self::Confirmed,
        Self::Reinforced,
        Self::Contradicted,
        Self::Quarantined,
        Self::Promoted,
        Self::WouldPromote,
        Self::Consolidated,
        Self::WouldConsolidate,
        Self::Archived,
        Self::Forgotten,
        Self::Pinned,
        Self::Unpinned,
        Self::Served,
        Self::Closed,
        Self::Proposed,
        Self::Approved,
        Self::Declined,
    ];

    /// The kind's name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Written => "written",
            Self::Rejected => "rejected",
            Self::Confirmed => "confirmed",
            Self::Reinforced => "reinforced",
            Self::Contradicted => "contradicted",
            Self::Quarantined => "quarantined",
            Self::Promoted => "promoted",
            Self::WouldPromote => "would_promote",
            Self::Consolidated => "consolidated",
            Self::WouldConsolidate => "would_consolidate",
            Self::Archived => "archived",
            Self::Forgotten => "forgotten",
            Self::Pinned => "pinned",
            Self::Unpinned => "unpinned",
            Self::Served => "served",
            Self::Closed => "closed",
            Self::Proposed => "proposed",
            Self::Approved => "approved",
            Self::Declined => "declined",
        }
    }

    /// The kind named `name`, if any.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == name)
    }
}

/// An event to record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewEvent {
    /// The memory world.
    pub space: SpaceId,
    /// What happened.
    pub kind: EventKind,
    /// The entry it is about, if any.
    pub entry: Option<EntryId>,
    /// The task it happened in, if any.
    pub task: Option<TaskId>,
    /// Who did it: an agent, `brasa` for a rule, or `human`.
    pub actor: String,
    /// Why, in one line.
    pub detail: String,
    /// When.
    pub at: Timestamp,
}

/// A recorded event, with its place in the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    /// Position in the log: increasing, never reused.
    pub seq: i64,
    /// The event.
    #[serde(flatten)]
    pub event: NewEvent,
}

#[cfg(test)]
mod tests {
    use super::EventKind;

    #[test]
    fn kinds_round_trip() {
        for kind in EventKind::ALL {
            assert_eq!(EventKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(EventKind::parse("nope"), None);
    }
}
