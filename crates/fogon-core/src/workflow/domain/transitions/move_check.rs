//! The move check: whether one `status_changed` activity of the history was a move its actor could
//! make (spec FOGO-172, "The move check"). Pure; it reads the history and the thread as they are
//! now and cuts them at the activity's time.

use super::check::check_move;
use super::facts::{Facts, History, MoveIssue, Refusal};
use super::table::Table;
use crate::workflow::domain::{AuthorKind, IssueThread};

/// The reason of an activity whose actor routing cannot attribute to a brigade role.
const UNKNOWN_ACTOR: &str = "unknown actor";

/// What the check says about one activity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MoveVerdict {
    /// A member moved it: never checked.
    Member,
    /// The server's own pull request merge: `system`, `to: done`, from `ready_for_human` or from
    /// `blocked` after `ready_for_human`. Never checked, never escalated.
    System,
    /// An agent of the brigade made a move its role may make.
    Allowed,
    /// The move is refused, with the rule (one line of fixed text, keys and statuses).
    Illegal(String),
}

impl MoveVerdict {
    /// The outcome kept in the state.
    #[must_use]
    pub fn outcome(&self) -> &'static str {
        match self {
            Self::Member => "member",
            Self::System => "system",
            Self::Allowed => "allowed",
            Self::Illegal(_) => "illegal_move",
        }
    }

    /// The refused rule, for an illegal move.
    #[must_use]
    pub fn rule(&self) -> Option<&str> {
        match self {
            Self::Illegal(rule) => Some(rule),
            _ => None,
        }
    }
}

/// Checks `history.activities[index]`, from the status the history says it left.
///
/// A member's move is `Member`. The pull request merge by the `system` actor is `System`
/// ("System moves" of the spec). An agent that is a brigade role is checked with [`check_move`] on
/// the facts just before the activity. Anything else (an agent of no role, a system actor, no actor
/// fields, any other system move) is `Illegal("unknown actor")`: an activity routing cannot attribute is never allowed.
///
/// # Errors
/// [`Refusal`] when the history or the thread is incomplete: no verdict can be given.
pub fn check_activity(
    table: &Table,
    issue: &MoveIssue,
    history: &History,
    thread: &IssueThread,
    index: usize,
) -> Result<MoveVerdict, Refusal> {
    let activity = &history.activities[index];
    let Some(actor) = &activity.actor else {
        return Ok(MoveVerdict::Illegal(UNKNOWN_ACTOR.into()));
    };
    let role = match &actor.kind {
        AuthorKind::Member => return Ok(MoveVerdict::Member),
        AuthorKind::Agent => table.role_of(actor.id.as_str()),
        AuthorKind::Other(kind) if kind == "system" => {
            return merged(table, issue, history, thread, index);
        }
        AuthorKind::Other(_) => None,
    };
    let Some(role) = role else {
        return Ok(MoveVerdict::Illegal(UNKNOWN_ACTOR.into()));
    };
    let facts = Facts::build_before(issue, history, thread, table, index)?;
    Ok(match check_move(table, role, &facts, &activity.to) {
        Ok(()) => MoveVerdict::Allowed,
        Err(Refusal(reason)) => MoveVerdict::Illegal(reason),
    })
}

/// A `system` activity: the merge of the pull request (`-> done` from `ready_for_human`, or from
/// `blocked` when `blocked_from` at that time was `ready_for_human`) is `System`; every other
/// system move is unknown.
fn merged(
    table: &Table,
    issue: &MoveIssue,
    history: &History,
    thread: &IssueThread,
    index: usize,
) -> Result<MoveVerdict, Refusal> {
    let activity = &history.activities[index];
    let unknown = Ok(MoveVerdict::Illegal(UNKNOWN_ACTOR.into()));
    if activity.to != "done" {
        return unknown;
    }
    match activity.from.as_str() {
        "ready_for_human" => Ok(MoveVerdict::System),
        "blocked" => {
            let facts = Facts::build_before(issue, history, thread, table, index)?;
            if facts.blocked_from.as_deref() == Some("ready_for_human") {
                Ok(MoveVerdict::System)
            } else {
                unknown
            }
        }
        _ => unknown,
    }
}
