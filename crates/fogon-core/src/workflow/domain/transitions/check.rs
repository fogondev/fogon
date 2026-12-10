//! `check_move`: whether a role may move an issue to a status now (spec FOGO-172, M0 to M6).
//!
//! Also the D19 limit on send-backs and M7 (`ready_for_human` only with the CISO's approval of the
//! integrated head), FOGO-180.

use super::facts::{Facts, HeaderFault, Message, Refusal};
use super::table::{CHIEF_OF_STAFF, Table};
use crate::factory::domain::Timestamp;
use crate::workflow::domain::MessageKind;

/// What the message must say: its kind, the `(gate, result)` of a verdict, and `from -> to`.
struct Wanted<'a> {
    kind: MessageKind,
    verdict: Option<(&'a str, &'a str)>,
    from: &'a str,
    to: &'a str,
}

fn says(message: Option<&Message>, wanted: &Wanted<'_>) -> bool {
    message.is_some_and(|m| {
        m.kind == wanted.kind
            && m.transition
                .as_ref()
                .is_some_and(|t| t.0 == wanted.from && t.1 == wanted.to)
            && wanted.verdict.is_none_or(|(gate, result)| {
                m.gate.as_deref() == Some(gate) && m.result.as_deref() == Some(result)
            })
    })
}

/// The refusal for a missing message: when the role's newest comment of the visit has an unreadable
/// header, it names that cause (fixed text only); otherwise it says `actor` has not posted `what`.
fn missing_message(
    table: &Table,
    facts: &Facts,
    actor: &str,
    wanted: &Wanted<'_>,
    what: &str,
) -> Refusal {
    let s = &facts.status;
    let not_posted = format!(
        "{actor} has not posted {what} for {} -> {} in this visit of {s}",
        wanted.from, wanted.to
    );
    let word = if wanted.kind == MessageKind::Verdict {
        "verdict"
    } else {
        "handoff"
    };
    Refusal(match facts.unreadable_newest(table, actor) {
        Some(HeaderFault::Missing) => format!(
            "{actor}'s comment in this visit of {s} has no readable header: it must start with a ```yaml block holding fogon: {word} (see ROLE.md)"
        ),
        Some(HeaderFault::Invalid) => format!(
            "{actor}'s comment in this visit of {s} has an invalid header: its ```yaml block is not closed or breaks the message format (see ROLE.md)"
        ),
        None => not_posted,
    })
}

fn refuse<T>(why: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal(why.into()))
}

/// Whether `actor` may move the issue described by `facts` to `target`.
///
/// # Errors
/// [`Refusal`] with a one-line reason made of fixed text, keys and statuses.
pub fn check_move(table: &Table, actor: &str, facts: &Facts, target: &str) -> Result<(), Refusal> {
    let s = facts.status.as_str();
    let kind = facts.kind.as_deref();
    if target == s {
        return Ok(());
    }
    if !table.has(target) {
        return refuse(format!("{target} is not a status of this workflow"));
    }
    let own = table.handler(s) == Some(actor);
    let message = facts.newest_by(table, actor);
    if own && table.next(s) == Some(target) {
        let gate = table.is_gate(s);
        let wanted = Wanted {
            kind: if gate {
                MessageKind::Verdict
            } else {
                MessageKind::Handoff
            },
            verdict: gate.then_some((s, "approved")),
            from: s,
            to: target,
        };
        if !says(message, &wanted) {
            let what = if gate {
                "an approved verdict"
            } else {
                "a handoff"
            };
            return Err(missing_message(table, facts, actor, &wanted, what));
        }
        return if target == "ready_for_human" {
            check_head(table, facts, facts.entered, None)
        } else {
            Ok(())
        };
    }
    if own && table.is_gate(s) && table.back(s, kind) == Some(target) {
        let wanted = Wanted {
            kind: MessageKind::Verdict,
            verdict: Some((s, "rejected")),
            from: s,
            to: target,
        };
        if !says(message, &wanted) {
            let what = "a rejected verdict";
            return Err(missing_message(table, facts, actor, &wanted, what));
        }
        let n = rejections(table, facts, s);
        return if n < table.limit() {
            Ok(())
        } else {
            refuse(format!(
                "rejection limit reached (D19, {n} of {}): move to blocked",
                table.limit()
            ))
        };
    }
    if target == "blocked" && !matches!(s, "blocked" | "done" | "cancelled" | "backlog") {
        return Ok(());
    }
    if actor == CHIEF_OF_STAFF {
        chief_of_staff(table, facts, target)?;
        return Ok(());
    }
    refuse(format!(
        "{actor} may not move {} from {s} to {target}",
        facts.key
    ))
}

/// M5 and M6: the moves only the Chief of Staff makes. `Err` when this is not one of them.
fn chief_of_staff(table: &Table, facts: &Facts, target: &str) -> Result<(), Refusal> {
    let (s, kind) = (facts.status.as_str(), facts.kind.as_deref());
    if s == "blocked" {
        let (Some(from), Some(visit)) = (facts.blocked_from.as_deref(), facts.blocked_visit) else {
            return refuse("cannot tell where the issue was blocked from");
        };
        if target == "spec_ready" || from == target {
            return if target == "ready_for_human" {
                check_head(table, facts, visit.0, Some(visit.1))
            } else {
                Ok(())
            };
        }
        let verdict = facts
            .newest_between(
                table,
                table.handler(from).unwrap_or(""),
                visit.0,
                Some(visit.1),
            )
            .is_some_and(|m| {
                m.kind == MessageKind::Verdict
                    && m.gate.as_deref() == Some(from)
                    && m.result.as_deref() == Some("rejected")
            });
        if verdict && table.is_gate(from) && table.back(from, kind) == Some(target) {
            return Ok(());
        }
    }
    let allowed = match (s, target) {
        ("backlog", "todo" | "spec_ready") => true,
        ("backlog", "infra") => kind == Some("infrastructure"),
        ("backlog", "test_suite") => kind == Some("test_suite"),
        (_, "cancelled") => s != "done",
        ("ready_for_human", _) => table.back(s, kind) == Some(target),
        _ => false,
    };
    if allowed {
        Ok(())
    } else {
        refuse(format!(
            "{CHIEF_OF_STAFF} may not move {} from {s} to {target}",
            facts.key
        ))
    }
}

/// `count(G)` (D19, F2): the larger of the handler's rejected verdicts after the reset point and
/// the `fogon_rejects_<G>` counter (unreadable counts as the limit).
#[must_use]
pub fn rejections(table: &Table, facts: &Facts, gate: &str) -> u32 {
    let Some(id) = table.handler(gate).and_then(|role| table.agent(role)) else {
        return 0;
    };
    let reset = facts.resets.get(gate).copied();
    let verdicts = facts
        .messages
        .iter()
        .filter(|m| {
            m.author_id == id
                && m.kind == MessageKind::Verdict
                && m.gate.as_deref() == Some(gate)
                && m.result.as_deref() == Some("rejected")
                && reset.is_none_or(|r| m.at > r)
        })
        .count()
        + facts
            .edited
            .iter()
            .filter(|(author, at)| author == id && reset.is_none_or(|r| *at > r))
            .count();
    let metadata = facts
        .rejects
        .get(gate)
        .map_or(0, |m| m.count_with(table.limit()));
    u32::try_from(verdicts).unwrap_or(u32::MAX).max(metadata)
}

/// M7: the approval of the gate before `ready_for_human` (`qa_review`, or `security_review` in an
/// older template) in the visit `(from, until)` carries the head that was integrated (or, on an
/// infrastructure sub-issue, the head DevOps handed to the review).
fn check_head(
    table: &Table,
    facts: &Facts,
    from: Timestamp,
    until: Option<Timestamp>,
) -> Result<(), Refusal> {
    let gate = table
        .gate_before("ready_for_human")
        .unwrap_or("security_review");
    let reviewer = table.handler(gate).unwrap_or("");
    let approval = facts
        .newest_between(table, reviewer, from, until)
        .filter(|m| {
            m.kind == MessageKind::Verdict
                && m.gate.as_deref() == Some(gate)
                && m.result.as_deref() == Some("approved")
        })
        .and_then(|m| m.head.as_deref());
    let integrated = if facts.kind.as_deref() == Some("infrastructure") {
        newest_head(table, facts, "infra", |m| {
            m.kind == MessageKind::Handoff
                && m.transition
                    .as_ref()
                    .is_some_and(|t| t.0 == "infra" && t.1 == "security_review")
        })
    } else {
        newest_head(table, facts, "integration", |m| {
            m.kind == MessageKind::Verdict
                && m.gate.as_deref() == Some("integration")
                && m.result.as_deref() == Some("approved")
        })
    };
    match (approval, integrated) {
        (Some(a), Some(h)) if a == h => Ok(()),
        (None, _) => refuse(format!(
            "no approved {gate} verdict with a head in this visit"
        )),
        (_, None) => refuse("the integrated head is unknown"),
        _ => refuse("the approved head is not the integrated head"),
    }
}

/// The `head:` of the newest message that `step`'s handler wrote and `wanted` accepts.
fn newest_head<'a>(
    table: &Table,
    facts: &'a Facts,
    step: &str,
    wanted: impl Fn(&Message) -> bool,
) -> Option<&'a str> {
    let id = table.handler(step).and_then(|role| table.agent(role))?;
    facts
        .messages
        .iter()
        .rev()
        .find(|m| m.author_id == id && wanted(m))
        .and_then(|m| m.head.as_deref())
}
