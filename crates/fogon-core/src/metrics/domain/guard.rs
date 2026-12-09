//! What a run's messages say about the guard (D85): how many tool calls and text messages the run
//! made, and which tool calls the guard refused. Only counts and the guard's own refusal line are
//! kept; no other output of any tool ever is (a tool output can hold a secret).

use std::collections::HashSet;

use crate::factory::domain::{RemoteId, Role, Timestamp};

use super::IssueKey;

/// The longest reason that is kept, in characters.
pub const MAX_REASON: usize = 200;

/// One message of a run, as far as the guard figures need it. `output` is read to find a refusal
/// and is never kept.
#[derive(Debug, Clone, Copy)]
pub struct MessageEntry<'a> {
    /// The message's sequence number in the run.
    pub seq: u64,
    /// `tool_use`, `tool_result`, `text`, `thinking` or whatever the orchestrator sends.
    pub kind: &'a str,
    /// The tool name, when the message has one.
    pub tool: Option<&'a str>,
    /// The output of a `tool_result`.
    pub output: Option<&'a str>,
}

/// A tool call the guard refused: who, which tool, why, and the reason as a rule.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuardRefusal {
    /// The sequence number of the `tool_result` in its run.
    pub seq: u64,
    /// The tool that was refused, when the message or the refusal names it.
    pub tool: Option<String>,
    /// The role in `fogon policy (<role>)`.
    pub role: String,
    /// The refusal's reason: its first line, at most [`MAX_REASON`] printable ASCII characters.
    pub reason: String,
    /// The reason with issue keys, statuses, roles and numbers replaced by placeholders.
    pub rule: String,
}

/// What a run's messages hold that the metrics keep.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMessages {
    /// The run (orchestrator ID).
    pub run: RemoteId,
    /// Whether its messages could be read; a run whose messages are gone has zero counts that
    /// mean nothing.
    pub readable: bool,
    /// `tool_use` messages.
    pub tool_calls: u64,
    /// `text` messages.
    pub text_messages: u64,
    /// The guard's refusals, by sequence number.
    pub refusals: Vec<GuardRefusal>,
}

/// A run's messages as the state keeps them, with the run's issue and role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredRunMessages {
    /// The key of the run's issue.
    pub issue_key: IssueKey,
    /// Role of the run's agent; `None` is reported as `unmapped`.
    pub role: Option<Role>,
    /// When the run started (else was created).
    pub at: Timestamp,
    /// The counts and refusals.
    pub messages: RunMessages,
}

impl RunMessages {
    /// A run whose messages cannot be read.
    #[must_use]
    pub fn unreadable(run: RemoteId) -> Self {
        Self {
            run,
            readable: false,
            tool_calls: 0,
            text_messages: 0,
            refusals: Vec::new(),
        }
    }

    /// Counts the entries of a run and keeps its guard refusals; an entry whose `seq` was seen
    /// before is ignored.
    #[must_use]
    pub fn summarize<'a>(
        run: RemoteId,
        entries: impl IntoIterator<Item = MessageEntry<'a>>,
    ) -> Self {
        let mut messages = Self {
            readable: true,
            ..Self::unreadable(run)
        };
        let mut seen = HashSet::new();
        for entry in entries {
            if !seen.insert(entry.seq) {
                continue;
            }
            match entry.kind {
                "tool_use" => messages.tool_calls += 1,
                "text" => messages.text_messages += 1,
                "tool_result" => {
                    if let Some(refusal) = entry
                        .output
                        .and_then(|output| read_guard_refusal(entry.seq, entry.tool, output))
                    {
                        messages.refusals.push(refusal);
                    }
                }
                _ => {}
            }
        }
        messages.refusals.sort_by_key(|refusal| refusal.seq);
        messages
    }
}

const PREFIX: &str = "PreToolUse:";
const MARKER: &str = "fogon policy (";
const MAX_ROLE: usize = 32;
const MAX_TOOL: usize = 64;

/// A tool name as the metrics keep it: 1-64 of letters, digits and `_ . : -`.
fn tool_name(text: &str) -> Option<String> {
    let valid = !text.is_empty()
        && text.len() <= MAX_TOOL
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b':' | b'-'));
    valid.then(|| text.to_owned())
}

/// The first line of `text`: up to a line break or an escaped one (`\n`, as JSON text has it).
fn first_line(text: &str) -> &str {
    let end = text
        .find(['\n', '\r'])
        .into_iter()
        .chain(text.find("\\n"))
        .min()
        .unwrap_or(text.len());
    &text[..end]
}

/// Printable ASCII only (anything else is `?`), at most [`MAX_REASON`] characters.
fn sanitize(text: &str) -> String {
    text.chars()
        .take(MAX_REASON)
        .map(|c| if (' '..='~').contains(&c) { c } else { '?' })
        .collect()
}

/// The refusal a tool output holds, when it is the guard's: it starts with `PreToolUse:` (one
/// leading `"` is skipped, the output may be JSON text) and has `fogon policy (<role>): <reason>`.
/// Nothing else of the output is read.
#[must_use]
pub fn read_guard_refusal(seq: u64, tool: Option<&str>, output: &str) -> Option<GuardRefusal> {
    let quoted = output.starts_with('"');
    let body = output.strip_prefix('"').unwrap_or(output);
    let after = body.strip_prefix(PREFIX)?;
    let at = after.find(MARKER)?;
    let rest = &after[at + MARKER.len()..];
    let close = rest.find(')')?;
    let role = &rest[..close];
    let role_ok = !role.is_empty()
        && role.len() <= MAX_ROLE
        && role
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !role_ok {
        return None;
    }
    let line = first_line(rest[close + 1..].strip_prefix(": ")?);
    let line = if quoted {
        line.strip_suffix('"').unwrap_or(line)
    } else {
        line
    };
    let reason = sanitize(line.trim());
    if reason.is_empty() {
        return None;
    }
    let from_prefix = after.split(' ').next().and_then(tool_name);
    Some(GuardRefusal {
        seq,
        tool: tool.and_then(tool_name).or(from_prefix),
        role: role.to_owned(),
        rule: normalize_rule(&reason),
        reason,
    })
}

/// The statuses of the shipped workflow that are not snake case (`templates/workflow/brigade.json`).
const PLAIN_STATUSES: [&str; 2] = ["backlog", "todo"];
/// Statuses that are also common words: replaced only beside a `->` or after `of`.
const AMBIGUOUS_STATUSES: [&str; 4] = ["blocked", "cancelled", "done", "integration"];

fn is_issue_key(word: &str) -> bool {
    word.split_once('-').is_some_and(|(prefix, number)| {
        let mut letters = prefix.bytes();
        prefix.len() >= 2
            && letters.next().is_some_and(|b| b.is_ascii_uppercase())
            && letters.all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
            && !number.is_empty()
            && number.bytes().all(|b| b.is_ascii_digit())
    })
}

fn is_snake_status(word: &str) -> bool {
    word.contains('_')
        && word.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
        && !word.ends_with('_')
}

/// A status position: beside a `->` or after `of`.
fn in_status_position(before: &str, after: &str) -> bool {
    let before = before.trim_end();
    before.ends_with("->")
        || before == "of"
        || before.ends_with(" of")
        || after.trim_start().starts_with("->")
}

fn placeholder(word: &str, before: &str, after: &str) -> Option<&'static str> {
    if is_issue_key(word) {
        Some("<issue>")
    } else if !word.is_empty() && word.bytes().all(|b| b.is_ascii_digit()) {
        Some("<n>")
    } else if Role::parse(word).is_some() {
        Some("<role>")
    } else if is_snake_status(word)
        || PLAIN_STATUSES.contains(&word)
        || (AMBIGUOUS_STATUSES.contains(&word) && in_status_position(before, after))
    {
        Some("<status>")
    } else {
        None
    }
}

/// `reason` with issue keys, statuses, roles and numbers replaced by `<issue>`, `<status>`,
/// `<role>` and `<n>`, so the same rule groups together.
#[must_use]
pub fn normalize_rule(reason: &str) -> String {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    let mut out = String::with_capacity(reason.len());
    let mut at = 0;
    while at < reason.len() {
        let rest = &reason[at..];
        let Some(first) = rest.chars().next() else {
            break;
        };
        let len = if is_word(first) {
            rest.find(|c: char| !is_word(c)).unwrap_or(rest.len())
        } else {
            first.len_utf8()
        };
        let piece = &rest[..len];
        match is_word(first)
            .then(|| placeholder(piece, &reason[..at], &reason[at + len..]))
            .flatten()
        {
            Some(replacement) => out.push_str(replacement),
            None => out.push_str(piece),
        }
        at += len;
    }
    out
}

#[cfg(test)]
#[path = "guard_tests.rs"]
mod tests;
