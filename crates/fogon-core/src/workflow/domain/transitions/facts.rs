//! What every rule reads about an issue, built from what the orchestrator returned (spec
//! FOGO-172, "Facts"). Pure: nothing here reads a clock or the network.

use std::collections::BTreeMap;

use super::table::{CHIEF_OF_STAFF, Table};
use crate::factory::domain::{RemoteId, Timestamp};
use crate::workflow::domain::ci_gate::{HeaderRead, RejectsMetadata, read_message_header};
use crate::workflow::domain::{Author, AuthorKind, IssueThread, MessageKind, ThreadComment};

/// The issue as `getIssue` returns it, with the fields the rules need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveIssue {
    /// The orchestrator's id.
    pub id: RemoteId,
    /// The key, for example `FOGO-173`.
    pub key: String,
    /// The status now.
    pub status: String,
    /// The project, when it has one.
    pub project_id: Option<String>,
    /// Who created the issue.
    pub creator: Author,
    /// When it was created.
    pub created_at: Timestamp,
    /// Whether it is a sub-issue.
    pub has_parent: bool,
    /// `fogon_kind` of its metadata: untrusted by itself.
    pub kind: Option<String>,
    /// `fogon_rejects_<gate>` of its metadata, by gate: untrusted, only a floor for the count.
    pub rejects: BTreeMap<String, RejectsMetadata>,
}

/// One `status_changed` activity of the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    /// The status left.
    pub from: String,
    /// The status entered.
    pub to: String,
    /// When.
    pub at: Timestamp,
    /// Who moved it, when the server says.
    pub actor: Option<Author>,
}

/// The status history of an issue.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    /// Its activities.
    pub activities: Vec<Activity>,
    /// Whether the server cut the activities: the history is then incomplete.
    pub truncated: bool,
}

/// A structured message (D16) written by an agent about this issue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// The agent that wrote it.
    pub author_id: String,
    /// When.
    pub at: Timestamp,
    /// `handoff`, `verdict`, ...
    pub kind: MessageKind,
    /// `gate:` of a verdict.
    pub gate: Option<String>,
    /// `result:` of a verdict.
    pub result: Option<String>,
    /// `transition: X -> Y`.
    pub transition: Option<(String, String)>,
    /// `head:` of the message.
    pub head: Option<String>,
}

/// Facts about one issue at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// The key.
    pub key: String,
    /// The status now (`S`).
    pub status: String,
    /// When the issue last entered `S` (`entered(S)`).
    pub entered: Timestamp,
    /// When `S` is `blocked`: the status it was blocked from.
    pub blocked_from: Option<String>,
    /// `fogon_kind`, only on a sub-issue the Chief of Staff created.
    pub kind: Option<String>,
    /// When `S` is `blocked`: when `blocked_from` was entered before the block, and the block.
    pub blocked_visit: Option<(Timestamp, Timestamp)>,
    /// By gate, the reset point of the D19 count (F2, N6).
    pub resets: BTreeMap<String, Timestamp>,
    /// `fogon_rejects_<gate>` of the metadata, by gate.
    pub rejects: BTreeMap<String, RejectsMetadata>,
    /// The messages, oldest first.
    pub messages: Vec<Message>,
}

/// Why a move is refused: one fixed line, never a token, body or comment text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal(pub String);

fn transition_of(value: &str) -> Option<(String, String)> {
    let (from, to) = value.split_once("->")?;
    let (from, to) = (from.trim(), to.trim());
    (!from.is_empty() && !to.is_empty() && !to.contains("->")).then(|| (from.into(), to.into()))
}

fn message_of(comment: &ThreadComment, key: &str) -> Option<Message> {
    if comment.author.kind != AuthorKind::Agent {
        return None;
    }
    let HeaderRead::Valid(header) = read_message_header(&comment.body) else {
        return None;
    };
    if header.scalar("task") != Some(key) {
        return None;
    }
    let scalar = |name| header.scalar(name).map(str::to_owned);
    Some(Message {
        author_id: comment.author.id.as_str().to_owned(),
        at: comment.at,
        kind: header.scalar("fogon")?.parse().ok()?,
        gate: scalar("gate"),
        result: scalar("result"),
        transition: header.scalar("transition").and_then(transition_of),
        head: scalar("head"),
    })
}

/// The reset point of each gate's D19 count: the move that ended a block at that gate (the first
/// move out of `blocked` after it), when a member or the Chief of Staff's agent made it (N6; a
/// move with no actor resets nothing). The newest such point wins.
fn resets(history: &History, table: &Table) -> BTreeMap<String, Timestamp> {
    let chief = table.agent(CHIEF_OF_STAFF);
    let allowed = |a: &Activity| {
        a.actor.as_ref().is_some_and(|who| {
            who.kind == AuthorKind::Member
                || (who.kind == AuthorKind::Agent && Some(who.id.as_str()) == chief)
        })
    };
    let mut out = BTreeMap::new();
    for block in history.activities.iter().filter(|a| a.to == "blocked") {
        let reset = history
            .activities
            .iter()
            .filter(|a| a.from == "blocked" && a.at > block.at)
            .min_by_key(|a| a.at)
            .filter(|a| allowed(a))
            .map(|a| a.at);
        if let Some(at) = reset {
            let slot = out.entry(block.from.clone()).or_insert(at);
            *slot = (*slot).max(at);
        }
    }
    out
}

impl Facts {
    /// Builds the facts of `issue`.
    ///
    /// # Errors
    /// [`Refusal`] when the thread or the history is incomplete.
    pub fn build(
        issue: &MoveIssue,
        history: &History,
        thread: &IssueThread,
        table: &Table,
    ) -> Result<Self, Refusal> {
        if thread.truncated || history.truncated {
            return Err(Refusal("issue history incomplete".into()));
        }
        let newest_to = |status: &str| {
            history
                .activities
                .iter()
                .filter(|a| a.to == status)
                .max_by_key(|a| a.at)
        };
        let blocked_from = (issue.status == "blocked")
            .then(|| newest_to("blocked").map(|a| a.from.clone()))
            .flatten();
        let blocked_visit = (issue.status == "blocked")
            .then(|| newest_to("blocked"))
            .flatten()
            .map(|block| {
                let entered = history
                    .activities
                    .iter()
                    .filter(|a| a.to == block.from && a.at < block.at)
                    .map(|a| a.at)
                    .max();
                (entered.unwrap_or(issue.created_at), block.at)
            });
        let by_chief = issue.creator.kind == AuthorKind::Agent
            && table.agent(CHIEF_OF_STAFF) == Some(issue.creator.id.as_str());
        let mut messages: Vec<Message> = thread
            .comments
            .iter()
            .filter_map(|c| message_of(c, &issue.key))
            .collect();
        messages.sort_by_key(|m| m.at);
        Ok(Self {
            key: issue.key.clone(),
            status: issue.status.clone(),
            entered: newest_to(&issue.status).map_or(issue.created_at, |a| a.at),
            blocked_from,
            kind: issue.kind.clone().filter(|_| by_chief && issue.has_parent),
            blocked_visit,
            resets: resets(history, table),
            rejects: issue.rejects.clone(),
            messages,
        })
    }

    /// The newest message by `role` written after `entered` (N1: an earlier visit never counts).
    #[must_use]
    pub fn newest_by(&self, table: &Table, role: &str) -> Option<&Message> {
        self.newest_between(table, role, self.entered, None)
    }

    /// The newest message by `role` written after `from` and, when given, before `until`.
    #[must_use]
    pub fn newest_between(
        &self,
        table: &Table,
        role: &str,
        from: Timestamp,
        until: Option<Timestamp>,
    ) -> Option<&Message> {
        let id = table.agent(role)?;
        self.messages
            .iter()
            .rev()
            .find(|m| m.author_id == id && m.at > from && until.is_none_or(|u| m.at < u))
    }
}
