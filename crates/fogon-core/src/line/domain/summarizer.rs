//! One run message to at most one action line (FOGO-85 "The action summarizer").

use super::path::{ShownPath, shown_path};
use crate::factory::domain::Timestamp;
use crate::shared::domain::{one_line, scrub};

/// The most bytes the adapter keeps of any text field of a message.
pub const MAX_FIELD_BYTES: usize = 256;
/// The most characters of a line.
const MAX_LINE: usize = 120;

/// Programs whose name a `Bash` line may show.
const PROGRAMS: [&str; 15] = [
    "cargo", "git", "gh", "multica", "make", "npm", "pnpm", "node", "python3", "ls", "cat", "grep",
    "find", "rustc", "fogon",
];

/// A text field of a message as the adapter kept it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    /// The first [`MAX_FIELD_BYTES`] bytes of the text, cut on a character boundary.
    pub text: String,
    /// Whether the text was longer and was cut.
    pub cut: bool,
}

/// What the line reads of one message of a run: no content, no tool output, nothing else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunMessage {
    /// Sequence number inside the run.
    pub seq: u64,
    /// When the message was written, when the orchestrator says.
    pub at: Option<Timestamp>,
    /// `text`, `tool_use`, `tool_result`, `error`, ...: only `tool_use` gives a line.
    pub kind: String,
    /// The tool's name.
    pub tool: Option<String>,
    /// The tool input's `file_path`, else `notebook_path`, else `path`.
    pub path: Option<Field>,
    /// The tool input's `command`.
    pub command: Option<Field>,
}

/// One action line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    /// The message's sequence number.
    pub seq: u64,
    /// When it happened.
    pub at: Option<Timestamp>,
    /// The text: scrubbed, escaped and at most 120 characters.
    pub text: String,
    /// The shown path, when an edit-type tool touched one that passed the path rule.
    pub touched: Option<String>,
}

/// The line of `message` for a run working in `work_dir`, or `None` when the message gives none.
#[must_use]
pub fn summarize(message: &RunMessage, work_dir: Option<&str>) -> Option<Line> {
    if message.kind != "tool_use" {
        return None;
    }
    let tool = message.tool.as_deref().unwrap_or_default();
    let path = || {
        message
            .path
            .as_ref()
            .and_then(|field| shown_path(&field.text, field.cut, work_dir))
    };
    let mut touched = None;
    let text = match tool {
        "Read" => with_path("Read", path().as_ref()),
        "Edit" | "MultiEdit" | "NotebookEdit" | "Write" => {
            let verb = if tool == "Write" { "Wrote" } else { "Edited" };
            let shown = path();
            touched = shown.as_ref().map(|path| path.as_str().to_owned());
            with_path(verb, shown.as_ref())
        }
        "Grep" | "Glob" => "Searched the code".to_owned(),
        "Bash" => bash(message.command.as_ref()),
        "Task" | "Agent" => "Started a helper".to_owned(),
        _ => other(tool),
    };
    Some(Line {
        seq: message.seq,
        at: message.at,
        text: finish(&text),
        touched,
    })
}

fn with_path(verb: &str, path: Option<&ShownPath>) -> String {
    format!("{verb} {}", path.map_or("a file", ShownPath::as_str))
}

fn bash(command: Option<&Field>) -> String {
    let program = command
        .and_then(|field| field.text.split_whitespace().next())
        .filter(|word| PROGRAMS.contains(word));
    match program {
        Some(program) => format!("Ran {program}"),
        None => "Ran a command".to_owned(),
    }
}

fn other(tool: &str) -> String {
    if let Some(rest) = tool.strip_prefix("mcp__") {
        if let Some((server, name)) = rest.split_once("__")
            && lower_name(server)
            && lower_name(name)
        {
            return format!("Used {server} {name}");
        }
        return "Used a tool".to_owned();
    }
    if (1..=32).contains(&tool.len()) && tool.bytes().all(|b| b.is_ascii_alphabetic()) {
        format!("Used {tool}")
    } else {
        "Used a tool".to_owned()
    }
}

/// `[a-z0-9_-]{1,32}`.
fn lower_name(name: &str) -> bool {
    (1..=32).contains(&name.len())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}

/// The pipeline every line goes through: `scrub` of each `/`-separated piece (a path's pieces were
/// checked already, so this only matters for the rest), then escape and cut.
fn finish(text: &str) -> String {
    let scrubbed: Vec<String> = text.split('/').map(scrub).collect();
    one_line(&scrubbed.join("/"), MAX_LINE)
}
