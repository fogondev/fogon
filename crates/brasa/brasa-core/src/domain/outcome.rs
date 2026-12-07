//! Outcomes: the verifiable results of a task that back what Brasa keeps.

use serde::{Deserialize, Serialize};

use super::{OutcomeId, TaskId, Timestamp};

/// What kind of judge produced an outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutcomeKind {
    /// A review gate's verdict (design review, security review, integration, QA).
    Gate,
    /// A continuous integration result.
    Ci,
    /// The work was merged.
    Merge,
    /// A decision by a person.
    Human,
}

impl OutcomeKind {
    /// The kind's name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Gate => "gate",
            Self::Ci => "ci",
            Self::Merge => "merge",
            Self::Human => "human",
        }
    }

    /// The kind named `name`, if any.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [Self::Gate, Self::Ci, Self::Merge, Self::Human]
            .into_iter()
            .find(|kind| kind.as_str() == name)
    }
}

/// A verifiable result of a task, reported by the host (never by the agent that learns from it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Outcome {
    /// The host's identity for it, for example `FOGO-85:security_review:2`.
    pub id: OutcomeId,
    /// The task it belongs to.
    pub task: TaskId,
    /// Who judged.
    pub kind: OutcomeKind,
    /// Whether the judge approved.
    pub passed: bool,
    /// One line on what was judged, shown as provenance.
    pub summary: String,
    /// When it happened.
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use super::OutcomeKind;

    #[test]
    fn kinds_round_trip() {
        for kind in [
            OutcomeKind::Gate,
            OutcomeKind::Ci,
            OutcomeKind::Merge,
            OutcomeKind::Human,
        ] {
            assert_eq!(OutcomeKind::parse(kind.as_str()), Some(kind));
        }
        assert_eq!(OutcomeKind::parse("vibes"), None);
    }
}
