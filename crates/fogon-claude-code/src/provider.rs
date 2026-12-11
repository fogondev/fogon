//! Claude Code as the eval's `AgentProvider` (FOGO-59 E4, E12, E16): the turn's arguments, the login
//! probe, and the stream-json lines read as core `StreamEvent`s. Also the host-side render of what
//! the container's installer writes (E9, N15).
//!
//! Read from Claude Code 2.1.332's `--help` inside the eval image: the flags below exist there
//! (`-p`, `--output-format`, `--verbose`, `--model`, `--permission-mode`, `--disallowedTools`);
//! `--max-turns` is accepted but not listed in `--help`. The CLI offers no way to read an OAuth
//! token from a file descriptor or a helper (`apiKeyHelper` is for API keys only), so the token
//! goes in `CLAUDE_CODE_OAUTH_TOKEN`, by name only (E12).

use std::collections::BTreeMap;

use fogon_core::evals::application::AgentProvider;
use fogon_core::evals::domain::{StreamEvent, ToolCall, tool_label};
use fogon_core::factory::application::AgentPolicy;
use fogon_core::metrics::domain::TokenCounts;
use serde_json::Value;

use crate::container_install::Source;
use crate::install::rendered_files;

/// Where the container's installer writes the stations' files (the run root's `config/`).
pub const CONTAINER_CONFIG_DIR: &str = "/eval/config";

/// The `CLAUDE_CONFIG_DIR` of a station inside the container.
#[must_use]
pub fn config_dir_of(station: &str) -> String {
    format!("{CONTAINER_CONFIG_DIR}/stations/{station}/claude")
}

/// A tripwire, not a lock (N12): the agent's own `claude` is refused by the guard's command list
/// and, by pattern, by Claude Code itself.
const DENIED_TOOLS: &str = "Bash(claude:*)";

/// Claude Code for the eval container.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClaudeCodeProvider;

impl AgentProvider for ClaudeCodeProvider {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn turn_args(&self, message: &str, model: Option<&str>, max_turns: u32) -> Vec<String> {
        // A message that starts with `-` would be read as a flag.
        let message = if message.starts_with('-') {
            format!(" {message}")
        } else {
            message.to_owned()
        };
        let mut args = vec!["-p".to_owned(), message];
        args.extend(["--output-format", "stream-json", "--verbose"].map(str::to_owned));
        if let Some(model) = model {
            args.extend(["--model".to_owned(), model.to_owned()]);
        }
        args.extend(["--max-turns".to_owned(), max_turns.to_string()]);
        args.extend(["--permission-mode", "bypassPermissions"].map(str::to_owned));
        args.extend(["--disallowedTools", DENIED_TOOLS].map(str::to_owned));
        args
    }

    fn login_probe_args(&self) -> Vec<String> {
        ["auth", "status"].map(str::to_owned).to_vec()
    }

    fn parse_line(&self, line: &str) -> Option<StreamEvent> {
        event_of(&serde_json::from_str(line).ok()?)
    }

    fn result_text(&self, line: &str) -> Option<String> {
        Self::result_text_of(line)
    }
}

impl ClaudeCodeProvider {
    /// The `error` and the `result` text of a stream-json `result` line, joined by `: `.
    fn result_text_of(line: &str) -> Option<String> {
        if !line.starts_with('{') || !line.contains("\"result\"") {
            return None;
        }
        let value: Value = serde_json::from_str(line).ok()?;
        if value.get("type")?.as_str()? != "result" {
            return None;
        }
        let parts: Vec<&str> = ["error", "result"]
            .iter()
            .filter_map(|key| value.get(*key)?.as_str())
            .filter(|text| !text.trim().is_empty())
            .collect();
        (!parts.is_empty()).then(|| parts.join(": "))
    }
}

/// One line of Claude Code's stream-json, or of a session transcript (the same message objects),
/// as the core understands it.
pub(crate) fn event_of(value: &Value) -> Option<StreamEvent> {
    match value.get("type")?.as_str()? {
        "assistant" => assistant(value),
        "result" => Some(StreamEvent::Result {
            total: counts(value.get("usage")?)?.total().unwrap_or(u64::MAX),
            num_turns: value
                .get("num_turns")
                .and_then(Value::as_u64)
                .and_then(|n| u32::try_from(n).ok()),
        }),
        _ => Some(StreamEvent::Other),
    }
}

/// An assistant message: its id (`msg_` and ASCII alphanumerics, `_` or `-`; anything else is not
/// a line of this format), its model and its usage.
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
        model: message
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned(),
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
fn counts(usage: &Value) -> Option<TokenCounts> {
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

/// Renders, on the host, what `fogon permissions install` writes inside the container for each
/// station (E9, N15), from the same policies the container installs from.
#[derive(Debug, Clone)]
pub struct ClaudeInstallRenderer {
    policies: BTreeMap<String, AgentPolicy>,
    guard: String,
    attribution: bool,
}

impl ClaudeInstallRenderer {
    /// A renderer for `policies`, with the guard at `guard` (the image's `/opt/fogon/bin/fogon`).
    #[must_use]
    pub fn new(policies: Vec<AgentPolicy>, guard: &str, attribution: bool) -> Self {
        Self {
            policies: policies
                .into_iter()
                .map(|p| (p.station.clone(), p))
                .collect(),
            guard: guard.to_owned(),
            attribution,
        }
    }

    fn policy(&self, station: &str) -> Result<&AgentPolicy, String> {
        self.policies
            .get(station)
            .ok_or_else(|| format!("no permissions for the station {station}"))
    }

    /// The permissions source of `station`: the policy and the attribution flag, every input of
    /// the container's render.
    ///
    /// # Errors
    /// When the renderer has no policy for `station`.
    pub fn source(&self, station: &str) -> Result<String, String> {
        Ok(Source::new(self.policy(station)?, self.attribution).to_json())
    }

    /// The files the container's installer writes for `station`, with their exact content.
    ///
    /// # Errors
    /// When the renderer has no policy for `station`.
    pub fn expected(&self, station: &str) -> Result<Vec<(String, String)>, String> {
        Ok(rendered_files(
            self.policy(station)?,
            &self.guard,
            CONTAINER_CONFIG_DIR,
            self.attribution,
        ))
    }
}
