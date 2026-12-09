//! The decision of the run routing (spec FOGO-172, "The decision"): what happens after a run
//! ended. Pure: it reads facts and returns an outcome with, when something is to be written, a
//! [`Plan`]. A [`Plan`] has no public constructor, so only [`route`] can make one.

use super::transitions::{
    Activity, CHIEF_OF_STAFF, Facts, History, Message, MoveIssue, Table, check_move, rejections,
};
use super::{AuthorKind, MessageKind};
use crate::factory::domain::Timestamp;

/// The role of the CI gate: its runs are never routed.
const CI_GATE: &str = "ci-gate";

/// Who an issue is assigned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Holder<'a> {
    /// Nobody.
    Nobody,
    /// An agent, by id.
    Agent(&'a str),
    /// A member: routing never takes an issue from one.
    Member,
}

impl<'a> Holder<'a> {
    /// The holder of `issue`.
    #[must_use]
    pub fn of(issue: &'a MoveIssue) -> Self {
        match &issue.assignee {
            None => Self::Nobody,
            Some(who) if who.kind == AuthorKind::Agent => Self::Agent(who.id.as_str()),
            Some(_) => Self::Member,
        }
    }
}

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

/// The writes of one decision: a note, the counters, a status and, at the D19 limit, the
/// assignment to the Chief of Staff. Only [`route`] builds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    expect: String,
    note: Option<String>,
    metadata: Option<(String, String)>,
    resume: Option<String>,
    status: Option<String>,
    assign_chief: bool,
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

    /// The sentence of the note to the Chief of Staff, posted first (R3).
    #[must_use]
    pub fn note(&self) -> Option<&str> {
        self.note.as_deref()
    }

    /// The status `fogon_resume_status` takes, written after the counter (R3).
    #[must_use]
    pub fn resume(&self) -> Option<&str> {
        self.resume.as_deref()
    }

    /// The status to move to.
    #[must_use]
    pub fn status(&self) -> Option<&str> {
        self.status.as_deref()
    }

    /// Whether the issue is assigned to the Chief of Staff after the status (R3).
    #[must_use]
    pub fn assigns_chief(&self) -> bool {
        self.assign_chief
    }
}

/// Statuses routing never moves an issue to or resumes it at (N2).
pub const FORBIDDEN_STATUSES: [&str; 4] = ["done", "cancelled", "backlog", "todo"];

/// What a routing note names besides the run: the move it escalates or the issue it could not read.
const NOTE_LABELS: [&str; 3] = ["run", "move", "issue"];

/// The header of a routing note for `run`: exactly what the adapter lets through.
#[must_use]
pub fn note_header(run: &str) -> String {
    note_header_for("run", run)
}

/// The header of a routing note naming `id` under `label` (`run`, `move` or `issue`).
#[must_use]
pub fn note_header_for(label: &str, id: &str) -> String {
    format!(
        "```yaml\nfogon: note\nfrom: fogond (router)\nto: [chief-of-staff]\n{label}: {id}\n```\n"
    )
}

/// The most a routing note may hold (4 KiB).
pub const MAX_NOTE_BYTES: usize = 4096;

/// The full text of the note for `run`: the fixed header, then one fixed sentence.
#[must_use]
pub fn note_text(run: &str, sentence: &str) -> String {
    note_text_for("run", run, sentence)
}

/// The full text of a note naming `id` under `label`: the fixed header, then one fixed sentence.
#[must_use]
pub fn note_text_for(label: &str, id: &str, sentence: &str) -> String {
    format!("{}{sentence}", note_header_for(label, id))
}

fn plain(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// Whether `text` is a routing note and nothing else: the fixed header with a `run:` id, then one
/// sentence of letters, digits, spaces, `-` and `_`, at most 4 KiB (N2 of the FOGO-174 review).
#[must_use]
pub fn note_allowed(text: &str) -> bool {
    let Some(rest) =
        text.strip_prefix("```yaml\nfogon: note\nfrom: fogond (router)\nto: [chief-of-staff]\n")
    else {
        return false;
    };
    let Some((label, rest)) = rest.split_once(": ") else {
        return false;
    };
    let Some((run, sentence)) = rest.split_once("\n```\n") else {
        return false;
    };
    text.len() <= MAX_NOTE_BYTES
        && NOTE_LABELS.contains(&label)
        && plain(run)
        && !sentence.is_empty()
        && sentence
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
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
            note: None,
            metadata: metadata.map(|(k, v)| (k.into(), v.into())),
            resume: None,
            status: status.map(Into::into),
            assign_chief: false,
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

impl Routed {
    /// A run recorded `superseded` with nothing to write.
    #[must_use]
    pub fn superseded() -> Self {
        record("superseded")
    }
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
    /// Who the issue is assigned to now.
    pub holder: Holder<'a>,
}

/// R1 to R4 and `judgment` for a run whose agent has role `role`.
#[must_use]
pub fn route(table: &Table, role: &str, run: &RunFacts, seen: &Seen<'_>) -> Routed {
    let Seen {
        moved,
        facts,
        history,
        holder,
    } = *seen;
    let wake = |sentence: String| woke(table, facts, holder, &sentence);
    let state = facts.status.as_str();
    let kind = facts.kind.as_deref();
    if let Some(last) = moved.iter().max_by_key(|a| a.at) {
        return agent_moved(table, facts, holder, last);
    }
    if let Some(handed) = blocked_without_chief(table, facts, holder) {
        return handed;
    }
    let Some(message) = newest_in_window(table, role, run, facts) else {
        return wake(format!("ended with no outcome run {}", safe(&run.status)));
    };
    if message.kind == MessageKind::Question {
        return wake("asked a question".to_owned());
    }
    let Some((from, to)) = message.transition.as_ref() else {
        return wake(format!("ended with no outcome run {}", safe(&run.status)));
    };
    if from != state {
        let later = history.activities.iter().any(|a| a.at > run.completed);
        return if later {
            record("superseded")
        } else {
            wake("message does not match the status of the issue".to_owned())
        };
    }
    if let Some(blocked) = limit_block(table, role, message, to, facts) {
        return blocked;
    }
    if let Err(refusal) = check_move(table, role, facts, to) {
        return wake(refused(from, to, role, Some(&refusal.0)));
    }
    let rejected =
        message.kind == MessageKind::Verdict && message.result.as_deref() == Some("rejected");
    if !rejected && table.next(state) == Some(to.as_str()) {
        return Routed {
            outcome: "applied_forward",
            plan: Some(Plan {
                expect: state.to_owned(),
                note: None,
                metadata: None,
                resume: None,
                status: Some(to.clone()),
                assign_chief: false,
            }),
        };
    }
    if rejected && table.is_gate(state) && table.back(state, kind) == Some(to.as_str()) {
        return Routed {
            outcome: "applied_back",
            plan: Some(Plan {
                expect: state.to_owned(),
                note: None,
                metadata: Some(gate_count(table, facts, state)),
                resume: None,
                status: Some(to.clone()),
                assign_chief: false,
            }),
        };
    }
    wake(refused(from, to, role, None))
}

/// An issue `blocked` and held by a brigade agent that is not the Chief of Staff (for example after
/// the router's own block whose assignment failed): the Chief of Staff gets it. An issue nobody or
/// a member holds is left alone. `None` when there is nothing to do.
#[must_use]
pub fn blocked_without_chief(table: &Table, facts: &Facts, holder: Holder<'_>) -> Option<Routed> {
    let stuck = matches!(holder, Holder::Agent(agent)
        if table.role_of(agent).is_some_and(|r| r != CHIEF_OF_STAFF));
    let handed = woke(table, facts, holder, "blocked without the Chief of Staff");
    (facts.status == "blocked" && stuck && handed.plan.is_some()).then_some(handed)
}

/// The outcome of a run that woke the Chief of Staff.
const WOKE: &str = "woke_chief_of_staff";

/// A run that needs the Chief of Staff: the writes of [`wake_chief`], or `judgment` when there is
/// nothing to write.
fn woke(table: &Table, facts: &Facts, holder: Holder<'_>, sentence: &str) -> Routed {
    wake_chief(table, &facts.status, holder, sentence).map_or_else(
        || record("judgment"),
        |plan| Routed {
            outcome: WOKE,
            plan: Some(plan),
        },
    )
}

/// R1: the run moved the issue. The counter floor after a send-back from a gate; the Chief of
/// Staff when the issue was left `blocked` without them.
fn agent_moved(table: &Table, facts: &Facts, holder: Holder<'_>, last: &Activity) -> Routed {
    if let Some(handed) = blocked_without_chief(table, facts, holder) {
        return handed;
    }
    if facts.status == "blocked" && holder == Holder::Nobody {
        let handed = woke(table, facts, holder, "blocked without the Chief of Staff");
        if handed.plan.is_some() {
            return handed;
        }
    }
    let sent_back = table.is_gate(&last.from)
        && table.back(&last.from, facts.kind.as_deref()) == Some(last.to.as_str());
    Routed {
        outcome: "agent_moved",
        plan: sent_back.then(|| Plan {
            expect: facts.status.clone(),
            note: None,
            metadata: Some(gate_count(table, facts, &last.from)),
            resume: None,
            status: None,
            assign_chief: false,
        }),
    }
}

/// `text` when a note may carry it, otherwise a fixed word: a note never holds a comment's text.
#[must_use]
pub fn safe(text: &str) -> &str {
    if plain(text) { text } else { "unknown" }
}

/// The sentence for a move `from` to `to` that was refused, with the refused rule when it is made
/// of words only.
#[must_use]
pub fn refused(from: &str, to: &str, by: &str, rule: Option<&str>) -> String {
    let mut sentence = format!(
        "move {} to {} by {} refused",
        safe(from),
        safe(to),
        safe(by)
    );
    let words = |r: &str| {
        !r.is_empty()
            && r.bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b' ' | b'-' | b'_'))
    };
    if let Some(rule) = rule.filter(|r| words(r)) {
        sentence.push(' ');
        sentence.push_str(rule);
    }
    sentence
}

/// The writes that hand an issue an illegal move left at `done`, `cancelled`, `backlog` or `todo`
/// to the Chief of Staff: the note and the assignment, with no resume status and no status write
/// (F2 of the security review: routing never moves an issue to those statuses, and never back).
/// `None` for any other status, or when the Chief of Staff already holds it or a member does.
#[must_use]
pub fn wake_chief_closed(
    table: &Table,
    status: &str,
    holder: Holder<'_>,
    sentence: &str,
) -> Option<Plan> {
    let chief = table.agent(CHIEF_OF_STAFF)?;
    let kept = match holder {
        Holder::Agent(agent) => agent == chief,
        Holder::Member => true,
        Holder::Nobody => false,
    };
    (FORBIDDEN_STATUSES.contains(&status) && !kept).then(|| Plan {
        expect: status.to_owned(),
        note: Some(sentence.to_owned()),
        metadata: None,
        resume: None,
        status: None,
        assign_chief: true,
    })
}

/// The writes that hand an issue at `status` to the Chief of Staff (FOGO-177): the note, the resume
/// status, `blocked` and the assignment. An issue already `blocked` keeps its resume status and
/// only gets the assignment; one already assigned to the Chief of Staff gets nothing. `None` when
/// there is nothing to write, or when the table cannot do it.
#[must_use]
pub fn wake_chief(table: &Table, status: &str, holder: Holder<'_>, sentence: &str) -> Option<Plan> {
    let chief = table.agent(CHIEF_OF_STAFF)?;
    if !table.has("blocked") || !table.has(status) || FORBIDDEN_STATUSES.contains(&status) {
        return None;
    }
    let blocked = status == "blocked";
    if blocked
        && matches!(holder, Holder::Agent(agent) if agent == chief || table.role_of(agent).is_none())
    {
        return None;
    }
    if blocked && holder == Holder::Member {
        return None;
    }
    Some(Plan {
        expect: status.to_owned(),
        note: Some(sentence.to_owned()),
        metadata: None,
        resume: (!blocked).then(|| status.to_owned()),
        status: (!blocked).then(|| "blocked".to_owned()),
        assign_chief: true,
    })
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

/// R3: the gate's handler posted a rejected verdict for the current status and the count is at the
/// D19 limit. The note carries fixed sentences, keys and status names only.
fn limit_block(
    table: &Table,
    role: &str,
    message: &Message,
    back: &str,
    facts: &Facts,
) -> Option<Routed> {
    let state = facts.status.as_str();
    let rejected = message.kind == MessageKind::Verdict
        && message.result.as_deref() == Some("rejected")
        && message.gate.as_deref() == Some(state);
    if !rejected
        || !table.is_gate(state)
        || table.handler(state) != Some(role)
        || table.back(state, facts.kind.as_deref()) != Some(back)
        || !table.has("blocked")
        || table.agent(CHIEF_OF_STAFF).is_none()
        || rejections(table, facts, state) < table.limit()
    {
        return None;
    }
    let key = if plain(&facts.key) {
        facts.key.as_str()
    } else {
        "this issue"
    };
    Some(Routed {
        outcome: "limit_blocked",
        plan: Some(Plan {
            expect: state.to_owned(),
            note: Some(format!("rejection limit reached on {key} at {state}")),
            metadata: Some(gate_count(table, facts, state)),
            resume: Some(back.to_owned()),
            status: Some("blocked".to_owned()),
            assign_chief: true,
        }),
    })
}
