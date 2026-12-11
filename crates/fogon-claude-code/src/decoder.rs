//! The events of a run, read out of Claude Code's `stream-json` output (D127). It shares the line
//! parsing and the token count with the turn meter (`stream.rs`), so the hook and the run events
//! agree on what a line says.

use std::collections::BTreeSet;

use fogon_core::metrics::domain::TokenCounts;
use fogon_core::work::domain::{EventKind, RunUsage};
use fogon_core::work::runtime::{Decoded, StreamDecoder, StreamEnd};
use serde_json::{Value, json};

use crate::stream::{MAX_LINE_BYTES, StreamEvent, TurnMeter, counts, event_of};

/// The longest tool result kept in an event, in bytes (the run's event cap is 16 KiB).
const MAX_RESULT_BYTES: usize = 2_000;
/// The longest tool call id kept.
const MAX_ID_BYTES: usize = 128;
/// `startup_failure_reason` of a `--resume` whose session does not exist here.
const RESUME_NOT_FOUND: &str = "resume_target_not_found";

/// Decodes the lines of one `claude` process.
#[derive(Debug, Default)]
pub struct ClaudeStreamDecoder {
    meter: TurnMeter,
    final_usage: TokenCounts,
    reported: TokenCounts,
    session: Option<String>,
    seen_tools: BTreeSet<String>,
    end: StreamEnd,
}

impl ClaudeStreamDecoder {
    /// A decoder for a new process.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn tokens(&self) -> TokenCounts {
        let live = self.meter.sum();
        TokenCounts {
            input: live.input.max(self.final_usage.input),
            output: live.output.max(self.final_usage.output),
            cache_read: live.cache_read.max(self.final_usage.cache_read),
            cache_write: live.cache_write.max(self.final_usage.cache_write),
        }
    }

    /// A `usage` event when the count moved since the last one.
    fn usage_event(&mut self, out: &mut Vec<Decoded>) {
        let now = self.tokens();
        if now == self.reported {
            return;
        }
        self.reported = now;
        out.push(Decoded {
            kind: EventKind::Usage,
            payload: json!({
                "input": now.input,
                "output": now.output,
                "cache_read": now.cache_read,
                "cache_write": now.cache_write,
            })
            .to_string(),
        });
    }

    fn init(&mut self, value: &Value, out: &mut Vec<Decoded>) {
        let Some(id) = value.get("session_id").and_then(Value::as_str) else {
            return;
        };
        if self.session.as_deref() != Some(id) {
            self.session = Some(id.to_owned());
            out.push(Decoded {
                kind: EventKind::Session,
                payload: id.to_owned(),
            });
        }
    }

    fn assistant(&mut self, value: &Value, out: &mut Vec<Decoded>) {
        let nested = value
            .get("parent_tool_use_id")
            .is_some_and(|parent| !parent.is_null());
        if let Some(event) = event_of(value) {
            let calls = match &event {
                StreamEvent::Usage { calls, .. } => calls.clone(),
                _ => Vec::new(),
            };
            self.meter.feed(event);
            if !nested {
                for call in calls {
                    if call.id.len() <= MAX_ID_BYTES && self.seen_tools.insert(call.id.clone()) {
                        out.push(Decoded {
                            kind: EventKind::ToolUse,
                            payload: json!({"id": call.id, "label": call.label}).to_string(),
                        });
                    }
                }
            }
        }
        if !nested {
            let blocks = value
                .pointer("/message/content")
                .and_then(Value::as_array)
                .into_iter()
                .flatten();
            for block in blocks {
                let text = block
                    .get("text")
                    .and_then(Value::as_str)
                    .filter(|_| block.get("type").and_then(Value::as_str) == Some("text"))
                    .filter(|text| !text.trim().is_empty());
                if let Some(text) = text {
                    self.end.text = Some(text.to_owned());
                    out.push(Decoded {
                        kind: EventKind::Text,
                        payload: text.to_owned(),
                    });
                }
            }
        }
        self.usage_event(out);
    }

    fn user(value: &Value, out: &mut Vec<Decoded>) {
        let nested = value
            .get("parent_tool_use_id")
            .is_some_and(|parent| !parent.is_null());
        if nested {
            return;
        }
        let blocks = value
            .pointer("/message/content")
            .and_then(Value::as_array)
            .into_iter()
            .flatten();
        for block in blocks {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let id = block
                .get("tool_use_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let content = match block.get("content") {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Array(parts)) => parts
                    .iter()
                    .filter_map(|part| part.get("text").and_then(Value::as_str))
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            out.push(Decoded {
                kind: EventKind::ToolResult,
                payload: json!({
                    "tool_use_id": id,
                    "is_error": block.get("is_error").and_then(Value::as_bool).unwrap_or(false),
                    "content": cut(&content, MAX_RESULT_BYTES),
                })
                .to_string(),
            });
        }
    }

    fn result(&mut self, value: &Value, out: &mut Vec<Decoded>) {
        if let Some(event) = event_of(value) {
            self.meter.feed(event);
        }
        if let Some(tokens) = value.get("usage").and_then(counts) {
            self.final_usage = tokens;
        }
        if self.session.is_none()
            && let Some(id) = value.get("session_id").and_then(Value::as_str)
        {
            self.session = Some(id.to_owned());
        }
        let missing =
            value.get("startup_failure_reason").and_then(Value::as_str) == Some(RESUME_NOT_FOUND);
        if missing {
            self.end.resume_missing = true;
            // The session that does not exist is not this run's: it is not reported as one.
            self.session = None;
        }
        if value.get("is_error").and_then(Value::as_bool) == Some(true) {
            let reason = value
                .pointer("/errors/0")
                .and_then(Value::as_str)
                .or_else(|| value.get("result").and_then(Value::as_str))
                .or_else(|| value.get("subtype").and_then(Value::as_str))
                .unwrap_or("the agent reported an error");
            self.end.error = Some(reason.to_owned());
        } else if let Some(text) = value
            .get("result")
            .and_then(Value::as_str)
            .filter(|text| !text.trim().is_empty())
        {
            self.end.text = Some(text.to_owned());
        }
        self.usage_event(out);
    }
}

impl StreamDecoder for ClaudeStreamDecoder {
    fn feed(&mut self, line: &str) -> Vec<Decoded> {
        let mut out = Vec::new();
        if line.len() > MAX_LINE_BYTES {
            return out;
        }
        let Ok(value) = serde_json::from_str::<Value>(line) else {
            return out;
        };
        match value.get("type").and_then(Value::as_str) {
            Some("system") if value.get("subtype").and_then(Value::as_str) == Some("init") => {
                self.init(&value, &mut out);
            }
            Some("assistant") => self.assistant(&value, &mut out),
            Some("user") => Self::user(&value, &mut out),
            Some("result") => self.result(&value, &mut out),
            _ => {}
        }
        out
    }

    fn usage(&self) -> RunUsage {
        let tokens = self.tokens();
        RunUsage {
            input_tokens: tokens.input,
            output_tokens: tokens.output,
            cache_read_tokens: tokens.cache_read,
            cache_creation_tokens: tokens.cache_write,
        }
    }

    fn session(&self) -> Option<String> {
        self.session.clone()
    }

    fn end(&self) -> StreamEnd {
        self.end.clone()
    }
}

/// `text` cut to `max` bytes at a character boundary.
fn cut(text: &str, max: usize) -> String {
    let mut end = text.len().min(max);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_owned()
}
