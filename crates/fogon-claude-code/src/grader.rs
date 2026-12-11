//! Claude Code as the eval's `ProseGrader` (FOGO-65 F4–F6, G6, G7): a call that can only answer.
//!
//! Flags read from Claude Code 2.1.332's `--help` inside the eval image: `--tools ""` ("" for
//! none), `--disallowedTools`, `--permission-mode`, `--max-turns` (accepted, not listed). The
//! barriers, none of which relies on another: no tool is offered, every built-in tool is denied in
//! the flag and in `settings.json`, no `bypassPermissions` (a tool that needs permission is refused
//! in `-p` mode), one turn, an empty mount, and a stream check that turns any tool block into
//! `ungraded`.
//!
//! The tool list below is every built-in tool of 2.1.332 that is known by name, plus the newer
//! ones the security review listed (N2). It could not be enumerated from the binary under the guard: the
//! `--tools ""` flag is what makes the list a second line and not the only one.

use fogon_core::evals::application::{GraderReading, ProseGrader};
use fogon_core::evals::domain::{StreamEvent, Verdict, printable};
use serde::Deserialize;
use serde_json::Value;

use crate::provider::ClaudeCodeProvider;

/// Built-in tools denied to the grader, in the flag and in its settings.
pub const GRADER_DENIED_TOOLS: [&str; 37] = [
    "Agent",
    "AskUserQuestion",
    "Bash",
    "BashOutput",
    "CronCreate",
    "CronDelete",
    "CronList",
    "Edit",
    "EnterPlanMode",
    "EnterWorktree",
    "ExitPlanMode",
    "ExitWorktree",
    "Glob",
    "Grep",
    "KillShell",
    "LS",
    "ListMcpResourcesTool",
    "MultiEdit",
    "Monitor",
    "NotebookEdit",
    "NotebookRead",
    "PushNotification",
    "Read",
    "ReadMcpResourceTool",
    "RemoteTrigger",
    "ScheduleWakeup",
    "SendMessage",
    "Skill",
    "SlashCommand",
    "Task",
    "TaskOutput",
    "TaskStop",
    "TodoWrite",
    "ToolSearch",
    "WebFetch",
    "WebSearch",
    "Write",
];

/// Claude Code as a grader.
#[derive(Debug, Clone, Copy, Default)]
pub struct ClaudeCodeGrader;

impl ProseGrader for ClaudeCodeGrader {
    fn name(&self) -> &'static str {
        "claude"
    }

    fn grader_args(&self, prompt: &str, model: &str) -> Vec<String> {
        // A prompt that starts with `-` would be read as a flag.
        let prompt = if prompt.starts_with('-') {
            format!(" {prompt}")
        } else {
            prompt.to_owned()
        };
        let mut args = vec!["--grader".to_owned(), "-p".to_owned(), prompt];
        args.extend(["--output-format", "stream-json", "--verbose"].map(str::to_owned));
        args.extend(["--model".to_owned(), model.to_owned()]);
        args.extend(["--max-turns", "1"].map(str::to_owned));
        args.extend(["--permission-mode", "default"].map(str::to_owned));
        args.extend(["--tools".to_owned(), String::new()]);
        args.extend([
            "--disallowedTools".to_owned(),
            GRADER_DENIED_TOOLS.join(","),
        ]);
        args
    }

    fn settings(&self) -> String {
        let settings = serde_json::json!({
            "permissions": {"deny": GRADER_DENIED_TOOLS.as_slice(), "defaultMode": "default"},
            "disableAllHooks": true,
            "enableAllProjectMcpServers": false,
        });
        format!(
            "{}\n",
            serde_json::to_string_pretty(&settings).unwrap_or_default()
        )
    }

    fn parse_line(&self, line: &str) -> Option<StreamEvent> {
        use fogon_core::evals::application::AgentProvider;
        ClaudeCodeProvider.parse_line(line)
    }

    fn result_text(&self, line: &str) -> Option<String> {
        use fogon_core::evals::application::AgentProvider;
        ClaudeCodeProvider.result_text(line)
    }

    fn read(&self, lines: &[String], asked: &[&str]) -> GraderReading {
        let mut tool_uses = 0u32;
        let mut result: Option<Value> = None;
        for line in lines {
            let Ok(value) = serde_json::from_str::<Value>(line) else {
                continue;
            };
            match value.get("type").and_then(Value::as_str) {
                Some("assistant") => {
                    tool_uses += blocks(&value, |kind| {
                        kind != "text" && kind != "thinking" && kind != "redacted_thinking"
                    });
                }
                Some("user") => tool_uses += blocks(&value, |kind| kind == "tool_result"),
                Some("result") => result = Some(value),
                _ => {}
            }
        }
        let verdicts = answer_of(result.as_ref(), asked);
        GraderReading {
            verdicts,
            tool_uses,
        }
    }
}

/// How many content blocks of the message have a type `count` accepts.
fn blocks(value: &Value, count: impl Fn(&str) -> bool) -> u32 {
    let list = value
        .get("message")
        .and_then(|m| m.get("content"))
        .and_then(Value::as_array);
    let n = list.map_or(0, |list| {
        list.iter()
            .filter(|b| count(b.get("type").and_then(Value::as_str).unwrap_or("?")))
            .count()
    });
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn answer_of(result: Option<&Value>, asked: &[&str]) -> Result<Vec<(Verdict, String)>, String> {
    let result = result.ok_or("no result")?;
    if result.get("is_error").and_then(Value::as_bool) == Some(true)
        || result.get("subtype").and_then(Value::as_str) != Some("success")
    {
        return Err("grader error".to_owned());
    }
    if result.get("num_turns").and_then(Value::as_u64).unwrap_or(1) > 1 {
        return Err("more than one turn".to_owned());
    }
    let text = result
        .get("result")
        .and_then(Value::as_str)
        .ok_or("no result text")?;
    parse_answer(text, asked)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    verdicts: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    criterion: String,
    verdict: Pass,
    reason: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum Pass {
    Pass,
    Fail,
}

/// Parses the grader's text as exactly `{"verdicts": [{"criterion", "verdict", "reason"}]}`, one
/// item per asked criterion, returned in the asked order.
///
/// # Errors
/// A short reason for the `ungraded` judgments of the call.
fn parse_answer(text: &str, asked: &[&str]) -> Result<Vec<(Verdict, String)>, String> {
    let answer: Answer = serde_json::from_str(text.trim_matches(|c: char| c.is_ascii_whitespace()))
        .map_err(|_| "invalid answer".to_owned())?;
    let mut found: Vec<Option<(Verdict, String)>> = vec![None; asked.len()];
    for item in answer.verdicts {
        let Some(at) = asked.iter().position(|id| *id == item.criterion) else {
            return Err("invalid answer: unknown criterion".to_owned());
        };
        if found[at].is_some() {
            return Err(format!("repeated criterion {}", printable(&item.criterion)));
        }
        if item.reason.chars().count() > fogon_core::evals::domain::MAX_REASON_CHARS {
            return Err("invalid answer: reason too long".to_owned());
        }
        let verdict = match item.verdict {
            Pass::Pass => Verdict::Pass,
            Pass::Fail => Verdict::Fail,
        };
        found[at] = Some((verdict, item.reason));
    }
    found
        .into_iter()
        .zip(asked)
        .map(|(f, id)| f.ok_or_else(|| format!("missing criterion {}", printable(id))))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = "{\"criterion\":\"a\",\"verdict\":\"pass\",\"reason\":\"r\"}";

    fn result(text: &str) -> String {
        serde_json::json!({"type": "result", "subtype": "success", "is_error": false, "num_turns": 1, "result": text}).to_string()
    }

    fn read(lines: &[String]) -> GraderReading {
        ClaudeCodeGrader.read(lines, &["a"])
    }

    #[test]
    fn the_arguments_and_the_denied_list_are_pinned() {
        let args = ClaudeCodeGrader.grader_args("-hello", "claude-sonnet-5-5");
        assert_eq!(
            args[..11],
            [
                "--grader",
                "-p",
                " -hello",
                "--output-format",
                "stream-json",
                "--verbose",
                "--model",
                "claude-sonnet-5-5",
                "--max-turns",
                "1",
                "--permission-mode",
            ]
        );
        assert_eq!(
            args[11..15],
            ["default", "--tools", "", "--disallowedTools"]
        );
        assert_eq!(args[15], GRADER_DENIED_TOOLS.join(","));
        assert_eq!(args.len(), 16);
        for tool in [
            "Bash",
            "Read",
            "Write",
            "Edit",
            "WebFetch",
            "Agent",
            "ToolSearch",
            "Monitor",
            "CronCreate",
            "ScheduleWakeup",
            "RemoteTrigger",
            "PushNotification",
            "EnterWorktree",
            "ListMcpResourcesTool",
            "NotebookRead",
        ] {
            assert!(GRADER_DENIED_TOOLS.contains(&tool), "{tool}");
        }
    }

    #[test]
    fn the_settings_deny_every_tool_and_nothing_else_is_on() {
        let settings: Value = serde_json::from_str(&ClaudeCodeGrader.settings()).unwrap();
        assert_eq!(
            settings["permissions"]["deny"].as_array().unwrap().len(),
            GRADER_DENIED_TOOLS.len()
        );
        assert_eq!(settings["permissions"]["defaultMode"], "default");
        assert_eq!(settings["disableAllHooks"], true);
        assert_eq!(settings["enableAllProjectMcpServers"], false);
        for key in ["hooks", "mcpServers", "sandbox"] {
            assert!(settings.get(key).is_none(), "{key}");
        }
    }

    #[test]
    fn a_valid_object_gives_the_verdicts() {
        let text = format!(" {{\"verdicts\":[{ONE}]}}\n");
        let reading = read(&[result(&text)]);
        assert_eq!(reading.verdicts.unwrap(), [(Verdict::Pass, "r".to_owned())]);
        assert_eq!(reading.tool_uses, 0);
    }

    #[test]
    fn every_other_shape_is_an_error() {
        let long = "x".repeat(301);
        for bad in [
            format!("Here: {{\"verdicts\":[{ONE}]}}"),
            format!("```json\n{{\"verdicts\":[{ONE}]}}\n```"),
            "{\"verdicts\":[]}".to_owned(),
            format!("{{\"verdicts\":[{ONE},{ONE}]}}"),
            format!("{{\"verdicts\":[{}]}}", ONE.replace("\"a\"", "\"z\"")),
            format!("{{\"verdicts\":[{}]}}", ONE.replace("pass", "maybe")),
            format!("{{\"verdicts\":[{}]}}", ONE.replace('}', ",\"x\":1}")),
            format!(
                "{{\"verdicts\":[{}]}}",
                ONE.replace("\"r\"", &format!("\"{long}\""))
            ),
            format!("{{\"verdicts\":[{ONE}],\"extra\":1}}"),
            "not json".to_owned(),
        ] {
            assert!(read(&[result(&bad)]).verdicts.is_err(), "{bad}");
        }
        assert!(
            ClaudeCodeGrader
                .read(&[result(&format!("{{\"verdicts\":[{ONE}]}}"))], &["a", "b"])
                .verdicts
                .is_err()
        );
    }

    #[test]
    fn an_error_a_second_turn_and_a_missing_result_are_errors() {
        let ok = format!("{{\"verdicts\":[{ONE}]}}");
        let with = |key: &str, value: Value| {
            let mut line: Value = serde_json::from_str(&result(&ok)).unwrap();
            line[key] = value;
            line.to_string()
        };
        for line in [
            with("is_error", Value::Bool(true)),
            with("subtype", Value::String("error_max_turns".into())),
            with("num_turns", Value::from(2)),
        ] {
            assert!(read(&[line]).verdicts.is_err());
        }
        assert_eq!(read(&[]).verdicts.unwrap_err(), "no result");
    }

    #[test]
    fn any_block_but_text_and_thinking_and_any_tool_result_counts_as_a_tool_use() {
        let assistant = |kind: &str| {
            serde_json::json!({"type": "assistant", "message": {"content": [{"type": kind}]}})
                .to_string()
        };
        let counted = |lines: Vec<String>| read(&lines).tool_uses;
        assert_eq!(counted(vec![assistant("text"), assistant("thinking")]), 0);
        assert_eq!(counted(vec![assistant("tool_use")]), 1);
        assert_eq!(counted(vec![assistant("server_tool_use")]), 1);
        let user =
            serde_json::json!({"type": "user", "message": {"content": [{"type": "tool_result"}]}})
                .to_string();
        assert_eq!(counted(vec![user]), 1);
    }
}
