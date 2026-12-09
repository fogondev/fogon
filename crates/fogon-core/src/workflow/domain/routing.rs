//! The decision of the run routing (spec FOGO-172, "The decision"): what happens after a run
//! ended. Pure: it reads facts and returns an outcome with, when something is to be written, a
//! [`Plan`]. A [`Plan`] has no public constructor, so only [`route`] can make one.

use super::MessageKind;
use super::transitions::{
    Activity, CHIEF_OF_STAFF, Facts, History, Message, Table, check_move, rejections,
};
use crate::factory::domain::Timestamp;

/// The role of the CI gate: its runs are never routed.
const CI_GATE: &str = "ci-gate";

/// What routing knows about the run itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunFacts {
    /// The run's agent id, when the orchestrator says.
    pub agent: Option<String>,
    /// The run's status as the orchestrator names it.
    pub status: String,
    /// `started_at`, or `created_at` when it never started.
    pub started: Timestamp,
    /// `completed_at`.
    pub completed: Timestamp,
}

/// What a run is recorded as with no write, in the spec's order, `illegal_move` first.
///
/// `illegal` is whether the run's agent moved illegally in its window (the move check's rows);
/// `later_run` whether a later run of the same issue is routed in the same cycle.
#[must_use]
pub fn classify(
    table: &Table,
    run: &RunFacts,
    illegal: bool,
    later_run: bool,
) -> Option<&'static str> {
    if illegal {
        return Some("illegal_move");
    }
    if run.status == "cancelled" {
        return Some("cancelled");
    }
    match run.agent.as_deref().and_then(|agent| table.role_of(agent)) {
        None => Some("unknown_agent"),
        Some(CI_GATE) => Some("self_routed"),
        Some(CHIEF_OF_STAFF) => Some("chief_of_staff_run"),
        Some(_) if later_run => Some("superseded"),
        Some(_) => None,
    }
}

/// The writes of one decision: a counter, then a status. Only [`route`] builds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    expect: String,
    metadata: Option<(String, String)>,
    status: Option<String>,
}

impl Plan {
    /// The status the decision assumed: a write stops when the issue is no longer there.
    #[must_use]
    pub fn expected_status(&self) -> &str {
        &self.expect
    }

    /// The counter to write (`fogon_rejects_<gate>` and its value), before the status.
    #[must_use]
    pub fn metadata(&self) -> Option<(&str, &str)> {
        self.metadata
            .as_ref()
            .map(|(key, value)| (key.as_str(), value.as_str()))
    }

    /// The status to move to.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }
}

#[cfg(test)]
impl Plan {
    /// A plan for the allow-list's tests; production code gets one only from [`route`].
    pub(crate) fn for_test(
        expect: &str,
        metadata: Option<(&str, &str)>,
        status: Option<&str>,
    ) -> Self {
        Self {
            expect: expect.into(),
            metadata: metadata.map(|(k, v)| (k.into(), v.into())),
            status: status.map(Into::into),
        }
    }
}

/// What routing decided about a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Routed {
    /// The outcome the run is recorded as, once the plan (if any) is written.
    pub outcome: &'static str,
    /// What to write.
    pub plan: Option<Plan>,
}

fn record(outcome: &'static str) -> Routed {
    Routed {
        outcome,
        plan: None,
    }
}

/// The counter of `gate`, rebuilt from the thread: never the stored value plus one.
fn gate_count(table: &Table, facts: &Facts, gate: &str) -> (String, String) {
    (
        format!("fogon_rejects_{gate}"),
        rejections(table, facts, gate).to_string(),
    )
}

/// What routing saw of the issue: the run agent's moves in its window (every one already
/// `allowed`), and the facts and history as the issue stands now.
#[derive(Debug, Clone, Copy)]
pub struct Seen<'a> {
    /// The run agent's activities in the run's window.
    pub moved: &'a [Activity],
    /// The facts now.
    pub facts: &'a Facts,
    /// The status history now.
    pub history: &'a History,
}

/// R1, R2, R4 and `judgment` for a run whose agent has role `role` (R3 is FOGO-187).
///
#[must_use]
pub fn route(table: &Table, role: &str, run: &RunFacts, seen: &Seen<'_>) -> Routed {
    let Seen {
        moved,
        facts,
        history,
    } = *seen;
    let state = facts.status.as_str();
    let kind = facts.kind.as_deref();
    if let Some(last) = moved.iter().max_by_key(|a| a.at) {
        let sent_back =
            table.is_gate(&last.from) && table.back(&last.from, kind) == Some(last.to.as_str());
        return Routed {
            outcome: "agent_moved",
            plan: sent_back.then(|| Plan {
                expect: state.to_owned(),
                metadata: Some(gate_count(table, facts, &last.from)),
                status: None,
            }),
        };
    }
    let Some(message) = newest_in_window(table, role, run, facts) else {
        return record("judgment");
    };
    let Some((from, to)) = message.transition.as_ref() else {
        return record("judgment");
    };
    if from != state {
        let later = history.activities.iter().any(|a| a.at > run.completed);
        return record(if later { "superseded" } else { "judgment" });
    }
    if check_move(table, role, facts, to).is_err() {
        return record("judgment");
    }
    let rejected =
        message.kind == MessageKind::Verdict && message.result.as_deref() == Some("rejected");
    if !rejected && table.next(state) == Some(to.as_str()) {
        return Routed {
            outcome: "applied_forward",
            plan: Some(Plan {
                expect: state.to_owned(),
                metadata: None,
                status: Some(to.clone()),
            }),
        };
    }
    if rejected && table.is_gate(state) && table.back(state, kind) == Some(to.as_str()) {
        return Routed {
            outcome: "applied_back",
            plan: Some(Plan {
                expect: state.to_owned(),
                metadata: Some(gate_count(table, facts, state)),
                status: Some(to.clone()),
            }),
        };
    }
    record("judgment")
}

/// `M`: the newest message by the run's agent created in `[started, completed]`.
fn newest_in_window<'a>(
    table: &Table,
    role: &str,
    run: &RunFacts,
    facts: &'a Facts,
) -> Option<&'a Message> {
    let id = table.agent(role)?;
    facts
        .messages
        .iter()
        .filter(|m| m.author_id == id && m.at >= run.started && m.at <= run.completed)
        .max_by_key(|m| m.at)
}
