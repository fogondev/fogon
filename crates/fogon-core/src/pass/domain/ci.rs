//! The CI roll-up of a commit (FOGO-94 Decision 6).

use std::collections::BTreeMap;

use crate::workflow::domain::ci_gate::CheckRun;

/// The state of a commit's checks, reduced to four values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ci {
    /// No check reported.
    None,
    /// Some check has not completed.
    Pending,
    /// Some check completed with a failing conclusion.
    Failing,
    /// Every check completed well.
    Passing,
}

impl Ci {
    /// The value the contract uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::None => "none",
            Self::Pending => "pending",
            Self::Failing => "failing",
            Self::Passing => "passing",
        }
    }
}

/// Rolls the check runs of a commit up. A re-run replaces its own earlier run (same app, same
/// name, greater id); a run of another app with the same name never hides it. Every run counts,
/// required or not.
#[must_use]
pub fn ci_rollup(runs: &[CheckRun]) -> Ci {
    let mut newest: BTreeMap<(Option<u64>, &str), &CheckRun> = BTreeMap::new();
    for run in runs {
        let slot = newest.entry((run.app_id, run.name.as_str())).or_insert(run);
        if run.id > slot.id {
            *slot = run;
        }
    }
    if newest.is_empty() {
        return Ci::None;
    }
    let failed = newest.values().any(|run| {
        run.status == "completed"
            && !matches!(
                run.conclusion.as_deref(),
                Some("success" | "neutral" | "skipped")
            )
    });
    if failed {
        Ci::Failing
    } else if newest.values().any(|run| run.status != "completed") {
        Ci::Pending
    } else {
        Ci::Passing
    }
}
