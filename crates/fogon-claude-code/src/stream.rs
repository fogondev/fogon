//! The count of a Claude Code stream (E-002, D103): what one line of stream-json or of a session
//! transcript says (the same message objects), and the meter that adds it up for the turn meter hook.
//! The agent shares the user of the transcript and can write lines into it, so the meter only ever
//! goes up.

use std::collections::{BTreeMap, BTreeSet};

use fogon_core::metrics::domain::TokenCounts;
use fogon_core::shared::domain::is_cf;
use serde_json::Value;

/// The longest line parsed; a longer one is skipped.
pub(crate) const MAX_LINE_BYTES: usize = 1024 * 1024;
/// The longest message id the meter keeps; a usage line with a longer one adds nothing.
/// Claude's ids are `msg_` plus about 24 characters.
const MAX_MESSAGE_ID_BYTES: usize = 128;
/// The most distinct message ids one turn may have; past it nothing new is counted.
const MAX_MESSAGE_IDS: usize = 100_000;

/// One line of the stream, as the meter understands it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum StreamEvent {
    /// An assistant message and its usage; the same id may come again.
    Usage {
        /// The message id.
        id: String,
        /// Its token counters.
        tokens: TokenCounts,
        /// The tool calls this line makes, labelled (see `tool_label`).
        calls: Vec<ToolCall>,
    },
    /// The final result with the turn's total, all four counters.
    Result {
        /// The total Claude Code reports.
        total: u64,
    },
    /// A line that costs nothing.
    Other,
}

/// One tool call of the agent: the id of the call (the same call may come again) and its label.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolCall {
    /// The id of the call.
    pub(crate) id: String,
    /// What is kept of it (`Read`, `Bash: git push`).
    pub(crate) label: String,
}

/// Adds up one turn's stream.
#[derive(Debug, Clone, Default)]
pub(crate) struct TurnMeter {
    messages: BTreeMap<String, TokenCounts>,
    /// The sum of every message's total, kept up to date by `feed`.
    live: u64,
    result_total: u64,
    seen_calls: BTreeSet<String>,
    calls: Vec<String>,
    calls_omitted: u32,
}

impl TurnMeter {
    /// An empty meter.
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Counts an event. A message id repeated counts once, at the highest value seen for each
    /// counter, so nothing the stream says can lower the total.
    pub(crate) fn feed(&mut self, event: StreamEvent) {
        match event {
            StreamEvent::Usage { id, .. } if id.len() > MAX_MESSAGE_ID_BYTES => {}
            StreamEvent::Usage { id, tokens, calls } => {
                if self.messages.len() >= MAX_MESSAGE_IDS && !self.messages.contains_key(&id) {
                    return;
                }
                let seen = self.messages.entry(id).or_default();
                let before = seen.total().unwrap_or(u64::MAX);
                seen.input = seen.input.max(tokens.input);
                seen.output = seen.output.max(tokens.output);
                seen.cache_read = seen.cache_read.max(tokens.cache_read);
                seen.cache_write = seen.cache_write.max(tokens.cache_write);
                // Kept as a running sum: the total is read on every line, and a turn may have up
                // to `MAX_MESSAGE_IDS` messages.
                let after = seen.total().unwrap_or(u64::MAX);
                self.live = self.live.saturating_add(after.saturating_sub(before));
                for call in calls {
                    self.call(call);
                }
            }
            StreamEvent::Result { total } => self.result_total = self.result_total.max(total),
            StreamEvent::Other => {}
        }
    }

    /// Keeps a tool call once, in order, up to [`MAX_TOOL_CALLS`]; the rest are counted. A call id
    /// repeated, or one past the bound of ids, adds nothing.
    fn call(&mut self, call: ToolCall) {
        if call.id.len() > MAX_MESSAGE_ID_BYTES
            || self.seen_calls.len() >= MAX_MESSAGE_IDS
            || !self.seen_calls.insert(call.id)
        {
            return;
        }
        if self.calls.len() < MAX_TOOL_CALLS {
            self.calls.push(call.label);
        } else {
            self.calls_omitted = self.calls_omitted.saturating_add(1);
        }
    }

    /// The labels of the tool calls, in order, at most [`MAX_TOOL_CALLS`].
    pub(crate) fn tool_calls(&self) -> &[String] {
        &self.calls
    }

    /// How many tool calls came after the ones [`Self::tool_calls`] lists.
    pub(crate) fn tool_calls_omitted(&self) -> u32 {
        self.calls_omitted
    }

    /// The four counters of the turn so far: the sum over the distinct messages.
    pub(crate) fn sum(&self) -> TokenCounts {
        self.messages
            .values()
            .fold(TokenCounts::default(), |all, one| TokenCounts {
                input: all.input.saturating_add(one.input),
                output: all.output.saturating_add(one.output),
                cache_read: all.cache_read.saturating_add(one.cache_read),
                cache_write: all.cache_write.saturating_add(one.cache_write),
            })
    }

    /// The turn's tokens so far: the larger of the live sum and the final `result` total.
    pub(crate) fn total(&self) -> u64 {
        self.live.max(self.result_total)
    }
}

/// One line of Claude Code's stream-json, or of a session transcript, as the meter understands it.
pub(crate) fn event_of(value: &Value) -> Option<StreamEvent> {
    match value.get("type")?.as_str()? {
        "assistant" => assistant(value),
        "result" => Some(StreamEvent::Result {
            total: counts(value.get("usage")?)?.total().unwrap_or(u64::MAX),
        }),
        _ => Some(StreamEvent::Other),
    }
}

/// An assistant message: its id (`msg_` and ASCII alphanumerics, `_` or `-`; anything else is not
/// a line of this format) and its usage.
fn assistant(value: &Value) -> Option<StreamEvent> {
    let message = value.get("message")?;
    let id = message.get("id")?.as_str()?;
    let valid = id.strip_prefix("msg_").is_some_and(|rest| {
        !rest.is_empty()
            && rest
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    });
    if !valid {
        return None;
    }
    Some(StreamEvent::Usage {
        id: id.to_owned(),
        tokens: counts(message.get("usage")?)?,
        calls: tool_calls(message),
    })
}

/// The `tool_use` blocks of a message, labelled (see `tool_label`: never more than the tool and,
/// for a shell command, its program and subcommand).
fn tool_calls(message: &Value) -> Vec<ToolCall> {
    let Some(blocks) = message.get("content").and_then(Value::as_array) else {
        return Vec::new();
    };
    blocks
        .iter()
        .filter(|block| block.get("type").and_then(Value::as_str) == Some("tool_use"))
        .filter_map(|block| {
            let id = block.get("id")?.as_str()?;
            let name = block.get("name")?.as_str()?;
            let command = block
                .get("input")
                .and_then(|input| input.get("command"))
                .and_then(Value::as_str);
            Some(ToolCall {
                id: id.to_owned(),
                label: tool_label(name, command),
            })
        })
        .collect()
}

/// The four counters of a `usage` object; a cache counter that is absent is zero.
pub(crate) fn counts(usage: &Value) -> Option<TokenCounts> {
    let get = |key: &str, required: bool| match usage.get(key) {
        None | Some(Value::Null) if !required => Some(0),
        other => other?.as_u64(),
    };
    Some(TokenCounts {
        input: get("input_tokens", true)?,
        output: get("output_tokens", true)?,
        cache_read: get("cache_read_input_tokens", false)?,
        cache_write: get("cache_creation_input_tokens", false)?,
    })
}

/// Replaces control (Cc) and format (Cf: bidi, zero-width, BOM) characters with `?`, so a tool
/// name from the transcript cannot carry an escape sequence into a record.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() || is_cf(c) { '?' } else { c })
        .collect()
}

/// The most tool calls kept; the rest are only counted.
const MAX_TOOL_CALLS: usize = 200;
/// The longest label, in characters.
const MAX_LABEL_CHARS: usize = 80;
/// The most subcommand words a label keeps after a known CLI (`multica issue comment add`).
const MAX_SUBCOMMANDS: usize = 3;

/// The label of one tool call: `Read`, `Write`, or `Bash: <program> <subcommands>`.
#[must_use]
fn tool_label(tool: &str, command: Option<&str>) -> String {
    let name = clip(&printable(tool));
    match (tool, command) {
        ("Bash", Some(command)) => match command_words(command) {
            Some(words) => clip(&format!("Bash: {words}")),
            None => name,
        },
        _ => name,
    }
}

/// The CLIs whose subcommands are a fixed vocabulary, so their words are safe to keep. Any other
/// program takes free text (`echo`, `curl`, `node`, `npx`, ...), and only its name is kept.
const KNOWN_CLIS: [&str; 9] = [
    "multica", "gh", "git", "fogon", "cargo", "docker", "make", "npm", "pnpm",
];
const OTHER: &str = "<other>";

/// The program of a shell command and, for a known CLI, its leading subcommand words. A leading
/// `VAR=value` is skipped (it may hold a secret). A program that is a path, a variable or anything
/// but a plain name is `<other>`. `None` for an empty command. A pipe, `;`, `&&` or a redirection
/// ends the subcommand words (none of them is a lowercase word).
fn command_words(command: &str) -> Option<String> {
    let mut words = command.split_whitespace().skip_while(|w| is_assignment(w));
    let program = words.next()?;
    if !is_program(program) {
        return Some(OTHER.to_owned());
    }
    let mut label = program.to_owned();
    if KNOWN_CLIS.contains(&program) {
        for word in words.take(MAX_SUBCOMMANDS).take_while(|w| is_subcommand(w)) {
            label.push(' ');
            label.push_str(word);
        }
    }
    Some(label)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
    })
}

/// A program is a plain name: no path, variable, quote or operator.
fn is_program(word: &str) -> bool {
    !word.is_empty()
        && word
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+'))
}

fn is_subcommand(word: &str) -> bool {
    word.bytes().next().is_some_and(|b| b.is_ascii_lowercase())
        && word
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn clip(text: &str) -> String {
    text.chars().take(MAX_LABEL_CHARS).collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn usage(id: &str, input: u64, output: u64) -> StreamEvent {
        StreamEvent::Usage {
            id: id.into(),
            tokens: TokenCounts {
                input,
                output,
                cache_read: 0,
                cache_write: 0,
            },
            calls: vec![],
        }
    }

    fn calling(id: &str, calls: &[(&str, &str)]) -> StreamEvent {
        StreamEvent::Usage {
            id: id.into(),
            tokens: TokenCounts::default(),
            calls: calls
                .iter()
                .map(|(id, label)| ToolCall {
                    id: (*id).into(),
                    label: (*label).into(),
                })
                .collect(),
        }
    }

    #[test]
    fn tool_calls_are_kept_in_order_and_once() {
        let mut meter = TurnMeter::new();
        meter.feed(calling("a", &[("t1", "Read")]));
        meter.feed(calling("a", &[("t2", "Bash: git push")]));
        meter.feed(calling("a", &[("t2", "Bash: git push")]));
        assert_eq!(meter.tool_calls(), ["Read", "Bash: git push"]);
        assert_eq!(meter.tool_calls_omitted(), 0);
    }

    #[test]
    fn tool_calls_past_the_cap_are_only_counted() {
        let mut meter = TurnMeter::new();
        for n in 0..MAX_TOOL_CALLS + 3 {
            meter.feed(calling("a", &[(&format!("t{n}"), "Read")]));
        }
        assert_eq!(meter.tool_calls().len(), MAX_TOOL_CALLS);
        assert_eq!(meter.tool_calls_omitted(), 3);
    }

    #[test]
    fn a_repeated_id_counts_once() {
        let mut meter = TurnMeter::new();
        meter.feed(usage("a", 10, 5));
        meter.feed(usage("a", 10, 5));
        meter.feed(usage("b", 1, 1));
        assert_eq!(meter.total(), 17);
    }

    #[test]
    fn a_forged_lower_usage_never_lowers_the_total() {
        let mut meter = TurnMeter::new();
        meter.feed(usage("a", 100, 50));
        meter.feed(usage("a", 1, 1));
        assert_eq!(meter.total(), 150);
        meter.feed(StreamEvent::Result { total: 200 });
        meter.feed(StreamEvent::Result { total: 5 });
        assert_eq!(meter.total(), 200);
    }

    #[test]
    fn a_result_alone_gives_the_total() {
        let mut meter = TurnMeter::new();
        meter.feed(StreamEvent::Result { total: 7 });
        assert_eq!(meter.total(), 7);
    }

    #[test]
    fn an_overlong_id_adds_nothing() {
        let mut meter = TurnMeter::new();
        meter.feed(usage(&"m".repeat(MAX_MESSAGE_ID_BYTES + 1), 10, 10));
        assert_eq!(meter.total(), 0);
        meter.feed(usage(&"m".repeat(MAX_MESSAGE_ID_BYTES), 10, 10));
        assert_eq!(meter.total(), 20);
    }

    #[test]
    fn the_id_set_is_bounded() {
        let mut meter = TurnMeter::new();
        for n in 0..MAX_MESSAGE_IDS {
            meter.feed(usage(&format!("id{n}"), 0, 0));
        }
        // A known id still counts; a new one past the bound is refused.
        meter.feed(usage("id0", 1, 1));
        meter.feed(usage("one-more", 1, 1));
        assert_eq!(meter.total(), 2);
    }

    #[test]
    fn a_line_that_is_not_the_format_is_not_an_event() {
        let usage = json!({"input_tokens": 1, "output_tokens": 1});
        let assistant =
            |id: &str| json!({"type": "assistant", "message": {"id": id, "usage": usage}});
        for id in [
            "", "msg_", "mid_abc", "msg_a b", "msg_é", "msg_a/b", "MSG_abc",
        ] {
            assert_eq!(event_of(&assistant(id)), None, "{id:?}");
        }
        assert!(event_of(&assistant("msg_ok-1_A")).is_some());
        for line in [
            json!([]),
            json!({"type": 7}),
            json!({"no": "type"}),
            json!({"type": "assistant"}),
            json!({"type": "assistant", "message": {"id": "msg_a"}}),
            json!({"type": "assistant", "message": {"id": "msg_a", "usage": {"input_tokens": -1, "output_tokens": 1}}}),
            json!({"type": "assistant", "message": {"id": "msg_a", "usage": {"input_tokens": "1", "output_tokens": 1}}}),
            json!({"type": "result"}),
        ] {
            assert_eq!(event_of(&line), None, "{line}");
        }
        assert_eq!(
            event_of(&json!({"type": "stream_event"})),
            Some(StreamEvent::Other)
        );
    }

    #[test]
    fn an_assistant_line_gives_its_usage_and_labelled_calls() {
        let line = json!({"type": "assistant", "message": {
            "id": "msg_a",
            "usage": {"input_tokens": 3, "output_tokens": 4, "cache_read_input_tokens": 5},
            "content": [
                {"type": "text", "text": "hi"},
                {"type": "tool_use", "id": "t1", "name": "Bash", "input": {"command": "git push origin x"}},
            ],
        }});
        let Some(StreamEvent::Usage { id, tokens, calls }) = event_of(&line) else {
            panic!("not a usage");
        };
        assert_eq!(id, "msg_a");
        assert_eq!((tokens.input, tokens.output, tokens.cache_read), (3, 4, 5));
        assert_eq!(tokens.cache_write, 0);
        assert_eq!(calls.len(), 1);
        assert_eq!(calls[0].label, "Bash: git push origin x");
        let result = json!({"type": "result", "usage": {"input_tokens": 1, "output_tokens": 2}});
        assert_eq!(event_of(&result), Some(StreamEvent::Result { total: 3 }));
    }

    fn bash(command: &str) -> String {
        tool_label("Bash", Some(command))
    }

    #[test]
    fn a_tool_without_a_command_is_its_name() {
        assert_eq!(tool_label("Read", None), "Read");
        assert_eq!(tool_label("Write", None), "Write");
        assert_eq!(tool_label("mcp__fogon__recall", None), "mcp__fogon__recall");
    }

    #[test]
    fn a_known_cli_keeps_its_subcommand_words() {
        assert_eq!(
            bash("multica issue comment add FOGO-1 --content-stdin"),
            "Bash: multica issue comment add"
        );
        assert_eq!(bash("gh pr view 12"), "Bash: gh pr view");
        assert_eq!(bash("fogon check --json"), "Bash: fogon check");
        assert_eq!(bash("git commit -m 'a secret message'"), "Bash: git commit");
        assert_eq!(bash("cargo test | tee out.txt"), "Bash: cargo test");
        assert_eq!(bash("make test && git push"), "Bash: make test");
        assert_eq!(bash("multica a b c d e"), "Bash: multica a b c");
    }

    #[test]
    fn any_other_program_is_only_its_name() {
        assert_eq!(bash("echo hunter2"), "Bash: echo");
        assert_eq!(bash("curl https://x?token=abc"), "Bash: curl");
        assert_eq!(bash("cat file"), "Bash: cat");
        assert_eq!(bash("node script"), "Bash: node");
        assert_eq!(bash("npx run-thing"), "Bash: npx");
        assert_eq!(bash("ls"), "Bash: ls");
    }

    #[test]
    fn a_leading_assignment_is_skipped_and_never_kept() {
        assert_eq!(bash("TOKEN=abc123 cargo build"), "Bash: cargo build");
        assert_eq!(bash("TOKEN=abc123 curl x"), "Bash: curl");
        assert_eq!(bash("TOKEN=abc123"), "Bash");
    }

    #[test]
    fn a_program_that_is_a_path_or_a_variable_is_other() {
        for command in [
            "$M issue list",
            "/usr/bin/env x",
            "./run secret",
            "$(evil) x",
            "\"quoted\" x",
            "(subshell)",
            "< in",
        ] {
            assert_eq!(bash(command), "Bash: <other>", "{command:?}");
        }
        for command in ["", "   "] {
            assert_eq!(bash(command), "Bash", "{command:?}");
        }
        assert_eq!(tool_label("Bash", None), "Bash");
    }

    #[test]
    fn a_label_is_bounded_and_printable() {
        assert_eq!(bash(&"x".repeat(500)).chars().count(), MAX_LABEL_CHARS);
        assert_eq!(tool_label("Bad\x1b[31mTool", None), "Bad?[31mTool");
    }
}
