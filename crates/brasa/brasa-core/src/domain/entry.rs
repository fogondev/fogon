//! Entries: the pieces of memory, live or archived.

use serde::{Deserialize, Serialize};

use super::{
    AgentId, EntryId, OutcomeId, OutcomeKind, ProfileId, SpaceId, TaskId, Tier, Timestamp,
};

/// An outcome cited as support for an entry: one confirmation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    /// The task the outcome belongs to.
    pub task: TaskId,
    /// The outcome.
    pub outcome: OutcomeId,
    /// Its kind, kept so promotion can count gate verdicts without asking the host again.
    pub kind: OutcomeKind,
}

/// Where an entry came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Provenance {
    /// The agent that wrote it, if an agent did.
    pub agent: Option<AgentId>,
    /// The task it was written in, if any.
    pub task: Option<TaskId>,
    /// Whether the run that wrote it read untrusted text. A tainted entry is never promoted and
    /// never exported.
    pub tainted: bool,
}

/// An entry to store: everything but the identity the store assigns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewEntry {
    /// The memory world it belongs to.
    pub space: SpaceId,
    /// Who it teaches.
    pub profile: ProfileId,
    /// Its tier.
    pub tier: Tier,
    /// The text, already validated.
    pub text: String,
    /// Where it came from.
    pub provenance: Provenance,
    /// The outcomes that support it, one per confirmation.
    pub evidence: Vec<Evidence>,
    /// Entries this one replaces (consolidation).
    pub supersedes: Vec<EntryId>,
    /// When it was written.
    pub created_at: Timestamp,
    /// When it expires unless confirmed again. `None`: no expiry.
    pub valid_until: Option<Timestamp>,
}

/// A live entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its identity.
    pub id: EntryId,
    /// The memory world it belongs to.
    pub space: SpaceId,
    /// Who it teaches.
    pub profile: ProfileId,
    /// Its tier.
    pub tier: Tier,
    /// The text.
    pub text: String,
    /// Where it came from.
    pub provenance: Provenance,
    /// The outcomes that support it, one per confirmation.
    pub evidence: Vec<Evidence>,
    /// Entries this one replaced.
    pub supersedes: Vec<EntryId>,
    /// When it was written.
    pub created_at: Timestamp,
    /// When it was last confirmed or reinforced.
    pub updated_at: Timestamp,
    /// When it expires unless confirmed again. `None`: no expiry.
    pub valid_until: Option<Timestamp>,
    /// Pinned by a person: never expires, never archived by a rule.
    pub pinned: bool,
    /// How many later outcomes contradicted it. A contradicted entry is not pushed into packs
    /// and not promoted until a person resolves it.
    pub contradictions: u32,
}

impl Entry {
    /// The entry `new` with identity `id`, as just written.
    #[must_use]
    pub fn from_new(id: EntryId, new: NewEntry) -> Self {
        Self {
            id,
            space: new.space,
            profile: new.profile,
            tier: new.tier,
            text: new.text,
            provenance: new.provenance,
            evidence: new.evidence,
            supersedes: new.supersedes,
            created_at: new.created_at,
            updated_at: new.created_at,
            valid_until: new.valid_until,
            pinned: false,
            contradictions: 0,
        }
    }

    /// The distinct tasks that confirmed it.
    #[must_use]
    pub fn confirming_tasks(&self) -> usize {
        let mut tasks: Vec<&TaskId> = self.evidence.iter().map(|e| &e.task).collect();
        tasks.sort();
        tasks.dedup();
        tasks.len()
    }

    /// The distinct gate verdicts that support it.
    #[must_use]
    pub fn gate_verdicts(&self) -> usize {
        let mut outcomes: Vec<&OutcomeId> = self
            .evidence
            .iter()
            .filter(|e| e.kind == OutcomeKind::Gate)
            .map(|e| &e.outcome)
            .collect();
        outcomes.sort();
        outcomes.dedup();
        outcomes.len()
    }

    /// Whether `outcome` is already cited.
    #[must_use]
    pub fn cites(&self, outcome: &OutcomeId) -> bool {
        self.evidence.iter().any(|e| &e.outcome == outcome)
    }

    /// The text's size in bytes, which the semantic cap counts.
    #[must_use]
    pub fn size(&self) -> usize {
        self.text.len()
    }
}

/// Why an entry left live memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveReason {
    /// A working note whose task closed.
    TaskClosed,
    /// An episodic entry that expired unconfirmed.
    Expired,
    /// Replaced by a consolidated entry.
    Superseded,
    /// A person asked to forget it.
    Forgotten,
    /// Undone by a rollback.
    RolledBack,
}

impl ArchiveReason {
    /// The reason's name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TaskClosed => "task_closed",
            Self::Expired => "expired",
            Self::Superseded => "superseded",
            Self::Forgotten => "forgotten",
            Self::RolledBack => "rolled_back",
        }
    }

    /// The reason named `name`, if any.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::TaskClosed,
            Self::Expired,
            Self::Superseded,
            Self::Forgotten,
            Self::RolledBack,
        ]
        .into_iter()
        .find(|reason| reason.as_str() == name)
    }
}

/// An archived entry: kept for history, never read by agents.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Archived {
    /// The entry as it was when it left.
    pub entry: Entry,
    /// Why it left.
    pub reason: ArchiveReason,
    /// When it left.
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn evidence(task: &str, outcome: &str, kind: OutcomeKind) -> Evidence {
        Evidence {
            task: TaskId::new(task).unwrap_or_else(|e| panic!("{e}")),
            outcome: OutcomeId::new(outcome).unwrap_or_else(|e| panic!("{e}")),
            kind,
        }
    }

    fn entry(evidence: Vec<Evidence>) -> Entry {
        let id = |s: &str| s.to_owned();
        Entry::from_new(
            EntryId::new(id("e1")).unwrap_or_else(|e| panic!("{e}")),
            NewEntry {
                space: SpaceId::new("s").unwrap_or_else(|e| panic!("{e}")),
                profile: ProfileId::new("alpha").unwrap_or_else(|e| panic!("{e}")),
                tier: Tier::Episodic,
                text: "Check fork PRs for token use.".into(),
                provenance: Provenance {
                    agent: None,
                    task: None,
                    tainted: false,
                },
                evidence,
                supersedes: vec![],
                created_at: Timestamp::from_unix(10),
                valid_until: None,
            },
        )
    }

    #[test]
    fn confirmations_count_distinct_tasks_and_gate_verdicts() {
        let e = entry(vec![
            evidence("t1", "o1", OutcomeKind::Gate),
            evidence("t1", "o2", OutcomeKind::Ci),
            evidence("t2", "o3", OutcomeKind::Gate),
            evidence("t2", "o3", OutcomeKind::Gate),
        ]);
        assert_eq!(e.confirming_tasks(), 2);
        assert_eq!(e.gate_verdicts(), 2);
        assert!(e.cites(&OutcomeId::new("o2").unwrap_or_else(|e| panic!("{e}"))));
        assert_eq!(e.updated_at, e.created_at);
        assert!(!e.pinned);
    }

    #[test]
    fn archive_reasons_round_trip() {
        for name in [
            "task_closed",
            "expired",
            "superseded",
            "forgotten",
            "rolled_back",
        ] {
            assert_eq!(
                ArchiveReason::parse(name).map(ArchiveReason::as_str),
                Some(name)
            );
        }
        assert_eq!(ArchiveReason::parse("lost"), None);
    }
}
