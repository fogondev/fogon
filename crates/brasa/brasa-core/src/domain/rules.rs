//! The rules of Brasa as pure functions: what is kept, what expires, what is promoted, and when
//! a consolidation is acceptable.
//!
//! No rule asks a model. Each takes plain values and returns a decision, so every number in
//! ADR-001 is pinned by a unit test here.

use super::{Entry, Evidence, Outcome, OutcomeId, OutcomeKind, Policy, Tier, Timestamp};

/// The evidence for a lesson: the cited outcomes that belong to the task, in citation order.
///
/// A lesson is kept as episodic memory only when this is not empty. Outcomes the task does not
/// have are ignored, so an agent cannot back a lesson with someone else's verdict.
#[must_use]
pub fn supporting_evidence(cited: &[OutcomeId], task_outcomes: &[Outcome]) -> Vec<Evidence> {
    let mut evidence: Vec<Evidence> = Vec::new();
    for id in cited {
        if evidence.iter().any(|e| &e.outcome == id) {
            continue;
        }
        if let Some(outcome) = task_outcomes.iter().find(|o| &o.id == id) {
            evidence.push(Evidence {
                task: outcome.task.clone(),
                outcome: outcome.id.clone(),
                kind: outcome.kind,
            });
        }
    }
    evidence
}

/// Whether a task ended well: it has outcomes and the latest one passed. Entries used in a task
/// that ended well are reinforced.
#[must_use]
pub fn ended_well(outcomes: &[Outcome]) -> bool {
    outcomes
        .iter()
        .max_by_key(|o| o.at)
        .is_some_and(|latest| latest.passed)
}

/// Whether a merge is among the outcomes.
#[must_use]
pub fn merged(outcomes: &[Outcome]) -> bool {
    outcomes
        .iter()
        .any(|o| o.kind == OutcomeKind::Merge && o.passed)
}

/// The new expiry of an episodic entry confirmed or used at `now`.
#[must_use]
pub fn renewed_until(now: Timestamp, policy: &Policy) -> Timestamp {
    now.plus_days(policy.episodic_days)
}

/// Whether `entry` has expired at `now`. Pinned entries and entries with no expiry never do.
#[must_use]
pub fn expired(entry: &Entry, now: Timestamp) -> bool {
    !entry.pinned && entry.valid_until.is_some_and(|until| until <= now)
}

/// Why an entry is not promoted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Hold {
    /// Only episodic entries are promoted.
    #[error("only episodic entries are promoted")]
    NotEpisodic,
    /// A run that wrote or confirmed it read untrusted text.
    #[error("it is tainted: a run behind it read untrusted text")]
    Tainted,
    /// A later outcome contradicted it.
    #[error("it was contradicted {0} time(s)")]
    Contradicted(u32),
    /// Not confirmed enough yet.
    #[error("confirmed by {tasks} task(s) and {gates} gate verdict(s)")]
    NotEnoughEvidence {
        /// Distinct confirming tasks.
        tasks: usize,
        /// Distinct gate verdicts.
        gates: usize,
    },
}

/// Whether `entry` is promoted to semantic memory under `policy`.
///
/// It is when it is episodic, untainted, never contradicted, and confirmed by
/// [`Policy::promote_tasks`] distinct tasks or [`Policy::promote_gate_verdicts`] gate verdicts.
///
/// # Errors
/// The [`Hold`] that keeps it episodic.
pub fn promotion(entry: &Entry, policy: &Policy) -> Result<(), Hold> {
    if entry.tier != Tier::Episodic {
        return Err(Hold::NotEpisodic);
    }
    if entry.provenance.tainted {
        return Err(Hold::Tainted);
    }
    if entry.contradictions > 0 {
        return Err(Hold::Contradicted(entry.contradictions));
    }
    let tasks = entry.confirming_tasks();
    let gates = entry.gate_verdicts();
    if tasks >= policy.promote_tasks || gates >= policy.promote_gate_verdicts {
        Ok(())
    } else {
        Err(Hold::NotEnoughEvidence { tasks, gates })
    }
}

/// Bytes of the semantic entries in `entries`.
#[must_use]
pub fn semantic_bytes(entries: &[Entry]) -> usize {
    entries
        .iter()
        .filter(|e| e.tier == Tier::Semantic)
        .map(Entry::size)
        .sum()
}

/// Whether a profile whose semantic memory is `entries` must consolidate before more is
/// promoted.
#[must_use]
pub fn needs_consolidation(entries: &[Entry], policy: &Policy) -> bool {
    semantic_bytes(entries) >= policy.semantic_cap_bytes
}

/// Why a consolidation is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConsolidationError {
    /// At least two entries must be merged.
    #[error("a consolidation merges at least two entries")]
    TooFew,
    /// An entry to merge is not a live semantic entry of the profile.
    #[error("entry {0} is not a live semantic entry of this profile")]
    NotSemantic(String),
    /// The same entry was listed twice.
    #[error("entry {0} is listed twice")]
    Duplicate(String),
    /// The merged text is not shorter than what it replaces.
    #[error(
        "the merged text has {merged} bytes; it must be shorter than the {replaced} it replaces"
    )]
    NotShorter {
        /// Bytes of the merged text.
        merged: usize,
        /// Bytes of the replaced entries.
        replaced: usize,
    },
    /// A pinned entry cannot be merged away.
    #[error("entry {0} is pinned")]
    Pinned(String),
}

/// Whether merging `replaced` into `merged_text` is acceptable.
///
/// Every replaced entry is accounted for by being listed: at least two, no repeats, all
/// semantic, none pinned. The merged text must be shorter than all of them together. That the
/// entries belong to the profile is checked by the use case, which loads them.
///
/// # Errors
/// The first [`ConsolidationError`] that applies.
pub fn check_consolidation(
    replaced: &[Entry],
    merged_text: &str,
) -> Result<(), ConsolidationError> {
    if replaced.len() < 2 {
        return Err(ConsolidationError::TooFew);
    }
    for (i, entry) in replaced.iter().enumerate() {
        if entry.tier != Tier::Semantic {
            return Err(ConsolidationError::NotSemantic(entry.id.to_string()));
        }
        if replaced[..i].iter().any(|e| e.id == entry.id) {
            return Err(ConsolidationError::Duplicate(entry.id.to_string()));
        }
        if entry.pinned {
            return Err(ConsolidationError::Pinned(entry.id.to_string()));
        }
    }
    let total: usize = replaced.iter().map(Entry::size).sum();
    if merged_text.len() >= total {
        return Err(ConsolidationError::NotShorter {
            merged: merged_text.len(),
            replaced: total,
        });
    }
    Ok(())
}

/// The evidence of a merged entry: every confirmation of the replaced ones, without repeats.
#[must_use]
pub fn merged_evidence(replaced: &[Entry]) -> Vec<Evidence> {
    let mut evidence: Vec<Evidence> = Vec::new();
    for e in replaced.iter().flat_map(|entry| entry.evidence.iter()) {
        if !evidence.iter().any(|kept| kept.outcome == e.outcome) {
            evidence.push(e.clone());
        }
    }
    evidence
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::{EntryId, NewEntry, ProfileId, Provenance, SpaceId, TaskId};

    fn id<T>(r: Result<T, crate::domain::IdError>) -> T {
        r.unwrap_or_else(|e| panic!("{e}"))
    }

    fn outcome(name: &str, task: &str, kind: OutcomeKind, passed: bool, at: i64) -> Outcome {
        Outcome {
            id: id(OutcomeId::new(name)),
            task: id(TaskId::new(task)),
            kind,
            passed,
            summary: format!("{name} summary"),
            at: Timestamp::from_unix(at),
        }
    }

    fn entry(name: &str, tier: Tier, evidence: &[(&str, &str, OutcomeKind)]) -> Entry {
        Entry::from_new(
            id(EntryId::new(name)),
            NewEntry {
                space: id(SpaceId::new("s")),
                profile: id(ProfileId::new("alpha")),
                tier,
                text: format!("lesson {name} text"),
                provenance: Provenance {
                    agent: None,
                    task: None,
                    tainted: false,
                },
                evidence: evidence
                    .iter()
                    .map(|(t, o, k)| Evidence {
                        task: id(TaskId::new(*t)),
                        outcome: id(OutcomeId::new(*o)),
                        kind: *k,
                    })
                    .collect(),
                supersedes: vec![],
                created_at: Timestamp::from_unix(0),
                valid_until: Some(Timestamp::from_unix(100)),
            },
        )
    }

    #[test]
    fn only_outcomes_of_the_task_support_a_lesson() {
        let task = vec![
            outcome("o1", "t1", OutcomeKind::Gate, true, 1),
            outcome("o2", "t1", OutcomeKind::Ci, false, 2),
        ];
        let cited = [
            id(OutcomeId::new("o2")),
            id(OutcomeId::new("other")),
            id(OutcomeId::new("o2")),
        ];
        let evidence = supporting_evidence(&cited, &task);
        assert_eq!(evidence.len(), 1);
        assert_eq!(evidence[0].kind, OutcomeKind::Ci);
        assert_eq!(
            supporting_evidence(&[id(OutcomeId::new("other"))], &task),
            vec![]
        );
    }

    #[test]
    fn a_task_ends_well_when_its_latest_outcome_passed() {
        let failed_then_fixed = [
            outcome("a", "t", OutcomeKind::Ci, false, 1),
            outcome("b", "t", OutcomeKind::Merge, true, 2),
        ];
        let fixed_then_failed = [
            outcome("a", "t", OutcomeKind::Ci, true, 3),
            outcome("b", "t", OutcomeKind::Gate, false, 4),
        ];
        assert!(ended_well(&failed_then_fixed));
        assert!(merged(&failed_then_fixed));
        assert!(!ended_well(&fixed_then_failed));
        assert!(!merged(&fixed_then_failed));
        assert!(!ended_well(&[]));
    }

    #[test]
    fn expiry_respects_pins_and_open_ended_entries() {
        let mut e = entry("e", Tier::Episodic, &[]);
        assert!(!expired(&e, Timestamp::from_unix(99)));
        assert!(expired(&e, Timestamp::from_unix(100)));
        e.pinned = true;
        assert!(!expired(&e, Timestamp::from_unix(1_000)));
        e.pinned = false;
        e.valid_until = None;
        assert!(!expired(&e, Timestamp::from_unix(1_000)));
        assert_eq!(
            renewed_until(Timestamp::from_unix(0), &Policy::default()).unix(),
            45 * 86_400
        );
    }

    #[test]
    fn promotion_needs_three_tasks_or_two_gate_verdicts() {
        let p = Policy::default();
        let two_tasks = entry(
            "e",
            Tier::Episodic,
            &[
                ("t1", "o1", OutcomeKind::Ci),
                ("t2", "o2", OutcomeKind::Gate),
            ],
        );
        assert_eq!(
            promotion(&two_tasks, &p),
            Err(Hold::NotEnoughEvidence { tasks: 2, gates: 1 })
        );
        let three_tasks = entry(
            "e",
            Tier::Episodic,
            &[
                ("t1", "o1", OutcomeKind::Ci),
                ("t2", "o2", OutcomeKind::Ci),
                ("t3", "o3", OutcomeKind::Merge),
            ],
        );
        assert_eq!(promotion(&three_tasks, &p), Ok(()));
        let two_gates = entry(
            "e",
            Tier::Episodic,
            &[
                ("t1", "o1", OutcomeKind::Gate),
                ("t1", "o2", OutcomeKind::Gate),
            ],
        );
        assert_eq!(promotion(&two_gates, &p), Ok(()));
    }

    #[test]
    fn tainted_contradicted_or_non_episodic_entries_are_never_promoted() {
        let p = Policy::default();
        let strong = [
            ("t1", "o1", OutcomeKind::Gate),
            ("t2", "o2", OutcomeKind::Gate),
            ("t3", "o3", OutcomeKind::Gate),
        ];
        let mut e = entry("e", Tier::Episodic, &strong);
        e.provenance.tainted = true;
        assert_eq!(promotion(&e, &p), Err(Hold::Tainted));
        e.provenance.tainted = false;
        e.contradictions = 1;
        assert_eq!(promotion(&e, &p), Err(Hold::Contradicted(1)));
        assert_eq!(
            promotion(&entry("w", Tier::Working, &strong), &p),
            Err(Hold::NotEpisodic)
        );
        assert_eq!(
            promotion(&entry("s", Tier::Semantic, &strong), &p),
            Err(Hold::NotEpisodic)
        );
    }

    #[test]
    fn the_semantic_cap_counts_semantic_bytes_only() {
        let p = Policy {
            semantic_cap_bytes: 20,
            ..Policy::default()
        };
        let a = entry("a", Tier::Semantic, &[]);
        let b = entry("b", Tier::Episodic, &[]);
        assert_eq!(semantic_bytes(&[a.clone(), b]), a.size());
        assert!(!needs_consolidation(std::slice::from_ref(&a), &p));
        assert!(needs_consolidation(
            &[a.clone(), entry("c", Tier::Semantic, &[])],
            &p
        ));
    }

    #[test]
    fn consolidation_must_merge_shorter_and_account_for_each_entry() {
        let a = entry("a", Tier::Semantic, &[("t1", "o1", OutcomeKind::Gate)]);
        let b = entry(
            "b",
            Tier::Semantic,
            &[
                ("t1", "o1", OutcomeKind::Gate),
                ("t2", "o2", OutcomeKind::Ci),
            ],
        );
        assert_eq!(
            check_consolidation(std::slice::from_ref(&a), "x"),
            Err(ConsolidationError::TooFew)
        );
        assert_eq!(
            check_consolidation(&[a.clone(), a.clone()], "x"),
            Err(ConsolidationError::Duplicate("a".into()))
        );
        let long = "x".repeat(a.size() + b.size());
        assert!(matches!(
            check_consolidation(&[a.clone(), b.clone()], &long),
            Err(ConsolidationError::NotShorter { .. })
        ));
        assert_eq!(
            check_consolidation(&[a.clone(), b.clone()], "merged"),
            Ok(())
        );
        let ep = entry("c", Tier::Episodic, &[]);
        assert_eq!(
            check_consolidation(&[a.clone(), ep], "m"),
            Err(ConsolidationError::NotSemantic("c".into()))
        );
        let mut pinned = b.clone();
        pinned.pinned = true;
        assert_eq!(
            check_consolidation(&[a.clone(), pinned], "m"),
            Err(ConsolidationError::Pinned("b".into()))
        );
        assert_eq!(merged_evidence(&[a, b]).len(), 2);
    }
}
