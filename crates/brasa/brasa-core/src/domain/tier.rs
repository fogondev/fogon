//! The three tiers of memory.

use serde::{Deserialize, Serialize};

/// How long a piece of memory lives and who sees it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tier {
    /// Short term: an agent's notes on the task at hand. Archived when the task closes.
    Working,
    /// Medium term: a lesson from a finished task, backed by an outcome of that task. Archived
    /// when it expires unconfirmed.
    Episodic,
    /// Long term: a rule of the profile, reached only by promotion. No expiry; capped in size.
    Semantic,
}

impl Tier {
    /// Every tier, shortest-lived first.
    pub const ALL: [Self; 3] = [Self::Working, Self::Episodic, Self::Semantic];

    /// The tier's name: `working`, `episodic` or `semantic`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Working => "working",
            Self::Episodic => "episodic",
            Self::Semantic => "semantic",
        }
    }

    /// The tier named `name`, if any.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|tier| tier.as_str() == name)
    }
}

impl std::fmt::Display for Tier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::Tier;

    #[test]
    fn names_round_trip() {
        for tier in Tier::ALL {
            assert_eq!(Tier::parse(tier.as_str()), Some(tier));
        }
        assert_eq!(Tier::parse("forever"), None);
    }
}
