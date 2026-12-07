//! The numbers behind the rules, in one place.

use serde::{Deserialize, Serialize};

/// Whether Brasa applies promotions or only records them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    /// Promotions are recorded as `would_promote` events and not applied, so a person can
    /// compare them with their own decisions before trusting Brasa (shadow mode).
    #[default]
    Supervised,
    /// Promotions are applied.
    Autonomous,
}

/// The tunable numbers of Brasa. [`Policy::default`] holds the values of ADR-001.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Policy {
    /// Whether promotions are applied.
    pub mode: Mode,
    /// Days an episodic entry lives without a new confirmation.
    pub episodic_days: u32,
    /// Distinct tasks that promote an episodic entry.
    pub promote_tasks: usize,
    /// Distinct gate verdicts that promote an episodic entry.
    pub promote_gate_verdicts: usize,
    /// Bytes of semantic memory per profile before consolidation is required.
    pub semantic_cap_bytes: usize,
    /// Working notes one agent may write in one task.
    pub max_notes_per_task: usize,
    /// Lessons one agent may submit when it closes a task.
    pub max_lessons_per_close: usize,
    /// Characters of one entry's text.
    pub max_entry_chars: usize,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            mode: Mode::Supervised,
            episodic_days: 45,
            promote_tasks: 3,
            promote_gate_verdicts: 2,
            semantic_cap_bytes: 4096,
            max_notes_per_task: 20,
            max_lessons_per_close: 5,
            max_entry_chars: 600,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, Policy};

    #[test]
    fn defaults_match_the_adr() {
        let p = Policy::default();
        assert_eq!(p.mode, Mode::Supervised);
        assert_eq!(
            (p.episodic_days, p.promote_tasks, p.promote_gate_verdicts),
            (45, 3, 2)
        );
        assert_eq!(p.semantic_cap_bytes, 4096);
    }
}
