//! `check_move`: whether a role may move an issue to a status now (spec FOGO-172, M0 to M6).
//!
//! The D19 limit and M7 (`ready_for_human`) belong to FOGO-180: until then a send-back is not
//! limited and every move to `ready_for_human` is refused.

use super::facts::{Facts, Message, Refusal};
use super::table::{CHIEF_OF_STAFF, Table};
use crate::workflow::domain::MessageKind;

const NO_HEAD_CHECK: &str = "ready_for_human check not available";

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
            return refuse(format!(
                "{actor} has not posted {what} for {s} -> {target} in this visit of {s}"
            ));
        }
        return if target == "ready_for_human" {
            refuse(NO_HEAD_CHECK)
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
        return if says(message, &wanted) {
            Ok(())
        } else {
            refuse(format!(
                "{actor} has not posted a rejected verdict for {s} -> {target} in this visit of {s}"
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
        let Some(from) = facts.blocked_from.as_deref() else {
            return refuse("cannot tell where the issue was blocked from");
        };
        if target == "spec_ready" || from == target {
            return if target == "ready_for_human" {
                refuse(NO_HEAD_CHECK)
            } else {
                Ok(())
            };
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
