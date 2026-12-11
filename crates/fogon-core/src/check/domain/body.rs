//! The `criteria` block of a pull request description (`fogon check`, D102): the agent lists each
//! criterion of the task (`AC1`, ...) and of the project's default done criteria (`DC1`, ...) with
//! the evidence that covers it. The description is text anybody can edit, so the parser reads a
//! small fixed shape and never echoes what it does not understand.
//!
//! ````text
//! ```criteria
//! - ac: AC1
//!   test: fogon-core check::domain::verdict_tests::all_green
//! - ac: AC2
//!   check: web-e2e
//! - ac: DC1
//!   not_run: needs a human to look at it
//! ```
//! ````

/// Most lines read inside the block.
const MAX_LINES: usize = 600;
/// Most characters of one value.
const MAX_VALUE: usize = 300;

/// One `- ac:` item of the block, before its values are checked.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Entry {
    /// The `ac:` value.
    pub ac: String,
    /// `test: <binary> <name>`: a nextest test seen passing in a required check.
    pub test: Option<String>,
    /// `check: <name>`: a CI check that passed on the head.
    pub check: Option<String>,
    /// `not_run: <reason>`: no automated evidence; the human confirms.
    pub not_run: Option<String>,
    /// A key written twice in the item.
    pub repeated: bool,
}

/// Why the description gives no criteria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BlockError {
    /// The description has no `criteria` block.
    #[error("the pull request description has no `criteria` block")]
    Missing,
    /// The block has no entries.
    #[error("the `criteria` block has no entries")]
    Empty,
    /// A line is not `- ac: ...` or `<key>: <value>` of a known key (1-based line in the block).
    #[error("line {0} of the `criteria` block is not understood")]
    Line(usize),
    /// The block runs past the closing fence or past the line limit.
    #[error("the `criteria` block is not closed or is too long")]
    Unclosed,
}

fn value(text: &str) -> String {
    let text = text.trim();
    let quoted = text.len() >= 2
        && ((text.starts_with('"') && text.ends_with('"'))
            || (text.starts_with('\'') && text.ends_with('\'')));
    let inner = if quoted {
        &text[1..text.len() - 1]
    } else {
        text
    };
    inner.chars().take(MAX_VALUE).collect()
}

fn set(slot: &mut Option<String>, repeated: &mut bool, text: &str) {
    if slot.is_some() {
        *repeated = true;
    }
    *slot = Some(value(text));
}

/// The entries of the first `criteria` block of `body`.
///
/// # Errors
/// A [`BlockError`] when there is no block, it is empty, unclosed or has a line it does not read.
pub fn criteria_block(body: &str) -> Result<Vec<Entry>, BlockError> {
    let mut lines = body.lines().map(str::trim);
    if !lines.any(|line| line == "```criteria") {
        return Err(BlockError::Missing);
    }
    let mut entries: Vec<Entry> = Vec::new();
    let mut closed = false;
    for (n, line) in lines.take(MAX_LINES).enumerate() {
        let at = n + 1;
        if line == "```" {
            closed = true;
            break;
        }
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (starts, rest) = match line.strip_prefix('-') {
            Some(rest) => (true, rest.trim_start()),
            None => (false, line),
        };
        let (key, text) = rest.split_once(':').ok_or(BlockError::Line(at))?;
        if starts {
            entries.push(Entry::default());
        }
        let entry = entries.last_mut().ok_or(BlockError::Line(at))?;
        match key.trim() {
            "ac" => set_ac(entry, text, starts),
            "test" => set(&mut entry.test, &mut entry.repeated, text),
            "check" => set(&mut entry.check, &mut entry.repeated, text),
            "not_run" => set(&mut entry.not_run, &mut entry.repeated, text),
            _ => return Err(BlockError::Line(at)),
        }
    }
    if !closed {
        return Err(BlockError::Unclosed);
    }
    if entries.is_empty() {
        return Err(BlockError::Empty);
    }
    Ok(entries)
}

fn set_ac(entry: &mut Entry, text: &str, first: bool) {
    if first || entry.ac.is_empty() {
        entry.ac = value(text);
    } else {
        entry.repeated = true;
    }
}
