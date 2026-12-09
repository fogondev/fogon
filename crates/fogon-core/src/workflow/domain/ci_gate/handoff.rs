//! The Developer's handoff as the CI gate reads it: a strict subset of YAML (CISO N2).
//!
//! Anyone who can comment can write a header, so this reader accepts flat `key: value` scalars,
//! flow lists of scalars and the one block list `criteria:` of `- ac: ...` items, and refuses
//! everything else (anchors, aliases, tags, merge keys, nested maps, multi-line scalars,
//! duplicate keys) and any header over 64 KiB or 1,000 lines.

use std::collections::BTreeMap;

use super::criteria::{Criterion, MappingError, parse_mapping};
use crate::evals::domain::MessageHeader;
use crate::factory::domain::Timestamp;
use crate::workflow::domain::{AuthorKind, ThreadComment};

/// Most bytes of a header.
pub const MAX_HEADER_BYTES: usize = 64 * 1024;
/// Most lines of a header.
pub const MAX_HEADER_LINES: usize = 1000;
/// The largest pull request number or id GitHub can return as a JSON number.
const MAX_ID: u64 = 1 << 53;

/// A value of a strict header: a scalar or a flow list of scalars.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Field {
    Scalar(String),
    List(Vec<String>),
}

/// A header that passed the strict reader.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StrictHeader {
    fields: BTreeMap<String, Field>,
    /// How many `- ac:` entries the `criteria:` list has.
    pub criteria: usize,
    /// The entries themselves, as written (validated by [`parse_mapping`]).
    pub entries: Vec<RawCriterion>,
}

/// One `- ac:` item of the `criteria:` list, before its values are checked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RawCriterion {
    /// The `ac:` value.
    pub ac: String,
    /// The `test:` value.
    pub test: Option<String>,
    /// The `not_run:` value.
    pub not_run: Option<String>,
    /// A `test:` or `not_run:` key written twice in the item.
    pub repeated: bool,
}

impl StrictHeader {
    /// The scalar under `key`.
    #[must_use]
    pub fn scalar(&self, key: &str) -> Option<&str> {
        match self.fields.get(key) {
            Some(Field::Scalar(value)) => Some(value),
            _ => None,
        }
    }
}

/// What the start of a comment held.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HeaderRead {
    /// No fenced `yaml` block at the start.
    Absent,
    /// A block the strict reader refuses.
    Invalid,
    /// A valid header.
    Valid(StrictHeader),
}

/// Reads the first fenced `yaml` block at the start of `body` with the strict subset.
#[must_use]
pub fn read_header(body: &str) -> HeaderRead {
    read_block(body, false)
}

/// Like [`read_header`] for the messages of every role: every top-level line is read strictly, but
/// the indented block under a key with no value (the `findings:` of a verdict) and a one-line flow
/// map (the CI gate's `criteria: {passed: N, not_run: M}`, the CISO's `scanners: {...}`) are
/// skipped: their keys are kept, their values never read.
#[must_use]
pub fn read_message_header(body: &str) -> HeaderRead {
    read_block(body, true)
}

fn read_block(body: &str, skip_blocks: bool) -> HeaderRead {
    let Some(fenced) = body.trim_start().strip_prefix("```") else {
        return HeaderRead::Absent;
    };
    let Some((info, inner)) = fenced.split_once('\n') else {
        return HeaderRead::Absent;
    };
    if !matches!(info.trim(), "yaml" | "yml") {
        return HeaderRead::Absent;
    }
    let Some((block, _)) = inner.split_once("\n```") else {
        return HeaderRead::Invalid;
    };
    if block.len() > MAX_HEADER_BYTES || block.lines().count() > MAX_HEADER_LINES {
        return HeaderRead::Invalid;
    }
    parse_block(block, skip_blocks).map_or(HeaderRead::Invalid, HeaderRead::Valid)
}

fn parse_block(block: &str, skip_blocks: bool) -> Option<StrictHeader> {
    let mut header = StrictHeader::default();
    let mut in_criteria = false;
    let mut skipping = false;
    for line in block.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        if line.contains('\t') {
            return None;
        }
        if skipping && (line.starts_with(' ') || line.starts_with("- ")) {
            continue;
        }
        if line.starts_with(' ') {
            if !in_criteria {
                return None;
            }
            criteria_line(trimmed, &mut header.entries)?;
            header.criteria = header.entries.len();
            continue;
        }
        in_criteria = false;
        skipping = false;
        let (key, value) = line.split_once(':')?;
        let key_ok = !key.is_empty()
            && key
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
        if !key_ok || header.fields.contains_key(key) {
            return None;
        }
        let value = value.trim();
        if value.is_empty() || value.starts_with('#') {
            if key == "criteria" {
                in_criteria = true;
            } else if skip_blocks {
                skipping = true;
            } else {
                return None;
            }
            header
                .fields
                .insert(key.to_owned(), Field::List(Vec::new()));
            continue;
        }
        if skip_blocks && value.starts_with('{') {
            // A one-line flow map (`criteria: {passed: 8, not_run: 1}` of the CI gate's verdict,
            // `scanners: {...}` of the CISO's): its key is kept, its value is never read.
            strip_comment(value)
                .trim_end()
                .ends_with('}')
                .then_some(())?;
            header
                .fields
                .insert(key.to_owned(), Field::List(Vec::new()));
            continue;
        }
        header.fields.insert(key.to_owned(), field(value)?);
    }
    Some(header)
}

/// One line of the `criteria:` block: a new `- ac: X` item, or the `test:`/`not_run:` of the open
/// one.
fn criteria_line(trimmed: &str, entries: &mut Vec<RawCriterion>) -> Option<()> {
    if let Some(entry) = trimmed.strip_prefix("- ") {
        let (key, value) = entry.split_once(':')?;
        let ac = scalar(value.trim()).filter(|ac| ac.len() <= 16)?;
        if key.trim() != "ac" {
            return None;
        }
        entries.push(RawCriterion {
            ac,
            ..RawCriterion::default()
        });
        return Some(());
    }
    let (key, value) = trimmed.split_once(':')?;
    let value = scalar(value.trim())?;
    let open = entries.last_mut()?;
    let slot = match key {
        "test" => &mut open.test,
        "not_run" => &mut open.not_run,
        _ => return None,
    };
    open.repeated |= slot.is_some();
    *slot = Some(value);
    Some(())
}

fn field(value: &str) -> Option<Field> {
    if let Some(inner) = value.strip_prefix('[') {
        let inner = strip_comment(inner);
        let inner = inner.trim_end().strip_suffix(']')?;
        let mut items = Vec::new();
        for item in inner.split(',').map(str::trim).filter(|i| !i.is_empty()) {
            items.push(scalar(item)?);
        }
        return Some(Field::List(items));
    }
    scalar(value).map(Field::Scalar)
}

fn strip_comment(text: &str) -> &str {
    text.split(" #").next().unwrap_or(text)
}

/// A plain or quoted scalar; `None` for anchors, aliases, tags, block scalars, maps and merge
/// keys.
fn scalar(value: &str) -> Option<String> {
    let first = value.chars().next()?;
    if matches!(
        first,
        '&' | '*' | '!' | '|' | '>' | '{' | '[' | '%' | '@' | '`'
    ) {
        return None;
    }
    if first == '"' || first == '\'' {
        let rest = &value[1..];
        let end = if first == '"' {
            quoted_end(rest)?
        } else {
            rest.find('\'')?
        };
        let after = rest[end + 1..].trim();
        if !(after.is_empty() || after.starts_with('#')) {
            return None;
        }
        return Some(rest[..end].replace("\\\"", "\"").replace("\\\\", "\\"));
    }
    let plain = strip_comment(value).trim();
    (!plain.is_empty() && plain != "<<").then(|| plain.to_owned())
}

fn quoted_end(rest: &str) -> Option<usize> {
    let mut escaped = false;
    for (at, c) in rest.char_indices() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => return Some(at),
            _ => escaped = false,
        }
    }
    None
}

/// The newest handoff of a thread, as the gate judges it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Handoff {
    /// When the comment was written.
    pub at: Timestamp,
    /// `in_dev -> integration` or `test_suite -> integration`.
    pub transition: String,
    /// The commit handed off; `None` when the header has no valid `head`.
    pub head: Option<String>,
    /// The pull request number; `None` when the header has no valid `pr`.
    pub pr: Option<u64>,
    /// The criteria mapping (part A3), or the first rule it breaks.
    pub criteria: Result<Vec<Criterion>, MappingError>,
}

impl Handoff {
    /// Whether it came from a QA automation task (part D).
    #[must_use]
    pub fn from_test_suite(&self) -> bool {
        self.transition.starts_with("test_suite")
    }

    /// Whether it carries a usable `head` and `pr`.
    #[must_use]
    pub fn is_complete(&self) -> bool {
        self.head.is_some() && self.pr.is_some()
    }
}

const TRANSITIONS: [&str; 2] = ["in_dev -> integration", "test_suite -> integration"];

/// The newest handoff for `key` by a member or an agent. A header the strict reader refuses still
/// counts as a handoff (with no `head` and `pr`) when the plain reader says it is one, so a
/// malformed handoff is a finding and not silently skipped.
#[must_use]
pub fn newest_handoff(comments: &[ThreadComment], key: &str) -> Option<Handoff> {
    comments
        .iter()
        .filter(|c| matches!(c.author.kind, AuthorKind::Agent | AuthorKind::Member))
        .filter_map(|c| handoff_of(c, key))
        .max_by_key(|h| h.at.0)
}

fn handoff_of(comment: &ThreadComment, key: &str) -> Option<Handoff> {
    let transition = |value: Option<&str>| {
        let value = value?.split_whitespace().collect::<Vec<_>>().join(" ");
        TRANSITIONS.contains(&value.as_str()).then_some(value)
    };
    match read_header(&comment.body) {
        HeaderRead::Absent => None,
        HeaderRead::Valid(header) => {
            if header.scalar("fogon") != Some("handoff") || header.scalar("task") != Some(key) {
                return None;
            }
            let transition = transition(header.scalar("transition"))?;
            let head = header
                .scalar("head")
                .filter(|h| {
                    h.len() == 40 && h.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
                })
                .map(str::to_owned);
            let pr = header
                .scalar("pr")
                .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|p| p.parse::<u64>().ok())
                .filter(|p| (1..MAX_ID).contains(p));
            Some(Handoff {
                at: comment.at,
                transition,
                head,
                pr,
                criteria: if header.fields.contains_key("criteria") {
                    parse_mapping(&header.entries)
                } else {
                    Err(MappingError::Missing)
                },
            })
        }
        HeaderRead::Invalid => {
            let plain = MessageHeader::parse(&comment.body)?;
            if plain.kind != "handoff" || plain.task != key {
                return None;
            }
            Some(Handoff {
                at: comment.at,
                transition: transition(plain.transition.as_deref())?,
                head: None,
                pr: None,
                criteria: Err(MappingError::Missing),
            })
        }
    }
}
