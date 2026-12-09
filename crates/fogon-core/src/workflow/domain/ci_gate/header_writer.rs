//! Writes the fenced `yaml` header of a brigade message from typed fields (E-001), and holds the
//! rules a message header must meet: the rubric's `header_valid` check and `fogon handoff` call
//! the same [`check_header`], so the writer cannot drift from what the grader and the guard read.

use std::fmt::Write;
use std::str::FromStr;

use super::handoff::{HeaderRead, read_message_header};
use crate::evals::domain::{MessageHeader, printable};
use crate::workflow::domain::MessageKind;

/// The entry of a role's `commands` that lets it run `fogon handoff` (E-001, toggle `handoff_tool`).
pub const HANDOFF_ENTRY: &str = "fogon handoff";

/// The fields of a header to write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeaderFields {
    /// `fogon:` the kind.
    pub kind: MessageKind,
    /// `from:`, `<agent name> (<role>)`.
    pub from: String,
    /// `to:` recipients, written as a flow list.
    pub to: Vec<String>,
    /// `task:` the issue key.
    pub task: String,
    /// `transition:` of a handoff, `A -> B`.
    pub transition: Option<String>,
    /// `gate:` of a verdict.
    pub gate: Option<String>,
    /// `result:` of a verdict.
    pub result: Option<String>,
    /// `head:` the commit judged, 7 to 40 lowercase hex characters.
    pub head: Option<String>,
    /// `pr:` the pull request number.
    pub pr: Option<u64>,
    /// `artifacts:` paths or URLs, written as a flow list.
    pub artifacts: Vec<String>,
    /// More scalar fields, in order; a value is quoted when it needs it.
    pub extra: Vec<(String, String)>,
    /// Lines written after the other fields as they are (a `findings:` block), from a YAML file.
    pub blocks: Option<String>,
}

impl Default for HeaderFields {
    fn default() -> Self {
        Self {
            kind: MessageKind::Note,
            from: String::new(),
            to: Vec::new(),
            task: String::new(),
            transition: None,
            gate: None,
            result: None,
            head: None,
            pr: None,
            artifacts: Vec::new(),
            extra: Vec::new(),
            blocks: None,
        }
    }
}

/// The rules of a header, one reason on failure: a known kind, `from`, `to` and `task` present,
/// `task` equal to the issue, a handoff with a transition, no transition on a question or a note,
/// a question to the Chief of Staff, and a header the guard reads (FOGO-190).
///
/// `author` is the role that posts the message.
///
/// # Errors
/// The first rule the header breaks.
pub fn check_header(
    header: &MessageHeader,
    body: &str,
    issue_key: &str,
    author: &str,
) -> Result<(), String> {
    // The guard counts a message only when it reads its header (FOGO-190); the grader's own reader
    // also takes a bare header, so the guard's reader decides here.
    if !matches!(read_message_header(body), HeaderRead::Valid(_)) {
        return Err("the header is not a fenced ```yaml block the guard reads".to_owned());
    }
    if MessageKind::from_str(&header.kind).is_err() {
        return Err(format!("unknown kind {}", printable(&header.kind)));
    }
    for (name, empty) in [
        ("from", header.from.is_empty()),
        ("to", header.to.is_empty()),
        ("task", header.task.is_empty()),
    ] {
        if empty {
            return Err(format!("header lacks {name}"));
        }
    }
    if header.task != issue_key {
        return Err(format!(
            "task {} is not the issue {issue_key}",
            printable(&header.task)
        ));
    }
    match (header.kind.as_str(), &header.transition) {
        ("handoff", None) => return Err("a handoff needs a transition".to_owned()),
        ("question" | "note", Some(_)) => {
            return Err(format!("a {} has no transition", header.kind));
        }
        _ => {}
    }
    if header.kind == "question"
        && author != "chief-of-staff"
        && !header.to.iter().any(|t| t == "chief-of-staff")
    {
        return Err("a question goes to chief-of-staff".to_owned());
    }
    Ok(())
}

/// The message to post: the header as a fenced `yaml` block, a blank line and `text`. `author` is
/// the role that posts it. The result is checked with [`check_header`] and the guard's reader
/// before it is returned.
///
/// # Errors
/// One line naming the rule the header breaks; nothing is to be posted then.
pub fn compose_message(fields: &HeaderFields, text: &str, author: &str) -> Result<String, String> {
    let mut block = String::new();
    let _ = writeln!(block, "fogon: {}", fields.kind);
    plain(&mut block, "from", &fields.from)?;
    if !fields.to.is_empty() {
        let list = list_of(&fields.to).ok_or("to cannot be written as a plain value")?;
        let _ = writeln!(block, "to: {list}");
    }
    plain(&mut block, "task", &fields.task)?;
    for (key, value) in [
        ("transition", &fields.transition),
        ("gate", &fields.gate),
        ("result", &fields.result),
    ] {
        if let Some(value) = value {
            plain(&mut block, key, value)?;
        }
    }
    if let Some(head) = &fields.head {
        if !(7..=40).contains(&head.len())
            || !head.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        {
            return Err("head must be 7 to 40 lowercase hex characters".to_owned());
        }
        let _ = writeln!(block, "head: {head}");
    }
    if let Some(pr) = fields.pr {
        let _ = writeln!(block, "pr: {pr}");
    }
    if !fields.artifacts.is_empty() {
        let list =
            list_of(&fields.artifacts).ok_or("artifacts cannot be written as a plain list")?;
        let _ = writeln!(block, "artifacts: {list}");
    }
    for (key, value) in &fields.extra {
        let key_ok = !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !key_ok {
            return Err(format!("field name {} is not a plain key", printable(key)));
        }
        if value.is_empty() || value.chars().any(char::is_control) {
            return Err(format!("{key} must be one non-empty line"));
        }
        let _ = writeln!(
            block,
            "{key}: {}",
            if is_plain(value) {
                value.clone()
            } else {
                quote(value)
            }
        );
    }
    if let Some(blocks) = &fields.blocks {
        if blocks
            .lines()
            .any(|line| line.trim_start().starts_with("```"))
        {
            return Err("the fields file cannot contain a ``` line".to_owned());
        }
        block.push_str(blocks);
        if !blocks.ends_with('\n') {
            block.push('\n');
        }
    }
    let message = format!("```yaml\n{block}```\n\n{text}");
    let Some(header) = MessageHeader::parse(&message) else {
        return Err("the header is not a fenced ```yaml block the guard reads".to_owned());
    };
    check_header(&header, &message, &fields.task, author)?;
    Ok(message)
}

/// A flow list of plain items, `[a, b]`; `None` when an item needs quotes or holds a separator.
fn list_of(items: &[String]) -> Option<String> {
    items
        .iter()
        .all(|item| is_plain(item) && !item.contains([',', '[', ']']))
        .then(|| format!("[{}]", items.join(", ")))
}

/// A core field: written plain, because the readers compare it as written.
fn plain(block: &mut String, key: &str, value: &str) -> Result<(), String> {
    if value.is_empty() {
        return Ok(());
    }
    if !is_plain(value) {
        return Err(format!("{key} cannot be written as a plain value"));
    }
    let _ = writeln!(block, "{key}: {value}");
    Ok(())
}

/// Whether the value reads back the same unquoted.
fn is_plain(value: &str) -> bool {
    !value.is_empty()
        && value == value.trim()
        && !value.chars().any(char::is_control)
        && !value.contains(": ")
        && !value.contains(" #")
        && !value.ends_with(':')
        && !value.starts_with([
            '&', '*', '!', '|', '>', '{', '[', '%', '@', '`', '"', '\'', '#', '-', '?', ',',
        ])
}

/// A double-quoted scalar, the escapes the strict reader undoes (`\"` and `\\`).
fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}
