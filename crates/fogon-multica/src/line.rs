//! [`RunMessageSource`] over the Multica REST API, coded against contract 1.7.0
//! (`listTaskMessages`, and `work_dir` of `listIssueRuns`).
//!
//! Only the fields the contract lists are deserialized, and each text field is cut to its first 256
//! bytes: `content`, `output` and every other field of a message are skipped by the parser and never
//! kept, logged or returned. A run's work directory is read from the run's top-level `work_dir`
//! (never from its `result`) and only to be handed to the caller.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::{RemoteId, Timestamp};
use fogon_core::line::application::{LineError, RunMessageSource};
use fogon_core::line::domain::{Field, MAX_FIELD_BYTES, RunMessage};
use fogon_core::shared::domain::parse_rfc3339;
use reqwest::Method;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::MulticaOrchestrator;
use crate::sync::uuid_text;

pub(crate) const TASK_MESSAGES: &str = "/api/tasks/{id}/messages";
const RUNS: &str = "/api/issues/{id}/task-runs";
/// Multica has no paging, so the whole answer is capped while it streams.
pub(crate) const MAX_MESSAGES_BYTES: usize = 32 * 1024 * 1024;
const MAX_RUNS_BYTES: usize = 8 * 1024 * 1024;

#[derive(Deserialize)]
struct MessageRow {
    seq: u64,
    #[serde(rename = "type")]
    kind: String,
    tool: Option<String>,
    created_at: Option<String>,
    input: Option<InputRow>,
}

#[derive(Deserialize)]
struct InputRow {
    file_path: Option<String>,
    notebook_path: Option<String>,
    path: Option<String>,
    command: Option<String>,
}

#[derive(Deserialize)]
struct RunWorkDir {
    id: String,
    work_dir: Option<String>,
}

/// The first 256 bytes of `text`, cut on a character boundary.
fn cut(text: String) -> Field {
    if text.len() <= MAX_FIELD_BYTES {
        return Field { text, cut: false };
    }
    let mut end = MAX_FIELD_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    Field {
        text: text[..end].to_owned(),
        cut: true,
    }
}

fn message_from(row: MessageRow) -> RunMessage {
    let input = row.input;
    let (path, command) = match input {
        Some(input) => (
            input.file_path.or(input.notebook_path).or(input.path),
            input.command,
        ),
        None => (None, None),
    };
    RunMessage {
        seq: row.seq,
        at: row
            .created_at
            .as_deref()
            .and_then(parse_rfc3339)
            .map(Timestamp),
        kind: row.kind,
        tool: row.tool,
        path: path.map(cut),
        command: command.map(cut),
    }
}

/// The messages of an answer, sorted by sequence number, each once, only those after `after`. A
/// message that does not parse is skipped: it cannot give a line.
fn messages_from(rows: &[Box<RawValue>], after: u64) -> Vec<RunMessage> {
    let mut messages: Vec<RunMessage> = rows
        .iter()
        .filter_map(|raw| serde_json::from_str::<MessageRow>(raw.get()).ok())
        .map(message_from)
        .filter(|message| message.seq > after)
        .collect();
    messages.sort_by_key(|message| message.seq);
    messages.dedup_by_key(|message| message.seq);
    messages
}

fn line_error(error: &OrchestratorError) -> LineError {
    match error {
        OrchestratorError::NotFound => LineError::NotFound,
        _ => LineError::Failed,
    }
}

#[async_trait]
impl RunMessageSource for MulticaOrchestrator {
    async fn run_messages(&self, run: &RemoteId, after: u64) -> Result<Vec<RunMessage>, LineError> {
        let id = uuid_text(run.as_str()).map_err(|e| line_error(&e))?;
        let path = format!("{}?since={after}", TASK_MESSAGES.replace("{id}", id));
        let sent = self
            .call(Method::GET, TASK_MESSAGES, &path, None)
            .await
            .map_err(|e| line_error(&e))?;
        let rows: Vec<Box<RawValue>> = self
            .read(sent, MAX_MESSAGES_BYTES)
            .await
            .map_err(|e| line_error(&e))?;
        Ok(messages_from(&rows, after))
    }

    async fn run_work_dir(
        &self,
        issue: &RemoteId,
        run: &RemoteId,
    ) -> Result<Option<String>, LineError> {
        let id = uuid_text(issue.as_str()).map_err(|e| line_error(&e))?;
        let path = RUNS.replace("{id}", id);
        let sent = self
            .call(Method::GET, RUNS, &path, None)
            .await
            .map_err(|e| line_error(&e))?;
        let rows: Vec<Box<RawValue>> = self
            .read(sent, MAX_RUNS_BYTES)
            .await
            .map_err(|e| line_error(&e))?;
        Ok(rows
            .iter()
            .filter_map(|raw| serde_json::from_str::<RunWorkDir>(raw.get()).ok())
            .find(|row| row.id.eq_ignore_ascii_case(run.as_str()))
            .and_then(|row| row.work_dir))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(json: &str) -> Vec<Box<RawValue>> {
        serde_json::from_str(json).expect("an array")
    }

    #[test]
    fn keeps_only_the_listed_fields_sorted_once_and_after_the_cursor() {
        let body = r#"[
            {"task_id":"t","issue_id":"i","seq":3,"type":"tool_use","tool":"Read","call_id":"c1",
             "content":"never","output":"never","output_truncated":true,
             "created_at":"2026-12-08T06:00:00.123456789Z",
             "input":{"file_path":"src/a.rs","command":"ls","other":{"deep":[1,2]}}},
            {"seq":1,"type":"text","content":"hello"},
            {"seq":3,"type":"tool_use","tool":"Edit"},
            {"seq":2,"type":"tool_result","tool":"Read","output":"secret"},
            {"seq":5,"type":"tool_use","tool":"NotebookEdit","input":{"notebook_path":"n.ipynb","path":"p"}},
            {"seq":6,"type":"tool_use","tool":"Grep","input":{"path":"src"}},
            {"seq":7,"type":"tool_use","input":"not an object"},
            {"type":"tool_use"},
            {"seq":8,"type":"error","content":"boom"}
        ]"#;
        let all = messages_from(&rows(body), 0);
        let seqs: Vec<u64> = all.iter().map(|m| m.seq).collect();
        assert_eq!(seqs, [1, 2, 3, 5, 6, 8]);
        let first = &all[2];
        assert_eq!(first.tool.as_deref(), Some("Read"));
        assert_eq!(
            first.path.as_ref().map(|f| f.text.as_str()),
            Some("src/a.rs")
        );
        assert_eq!(first.command.as_ref().map(|f| f.text.as_str()), Some("ls"));
        assert!(first.at.is_some());
        assert_eq!(
            all[3].path.as_ref().map(|f| f.text.as_str()),
            Some("n.ipynb")
        );
        assert_eq!(all[4].path.as_ref().map(|f| f.text.as_str()), Some("src"));
        assert_eq!(messages_from(&rows(body), 3).len(), 3);
    }

    #[test]
    fn text_fields_are_cut_to_256_bytes_on_a_character_boundary() {
        let long = format!("{}{}", "a".repeat(255), "ñ");
        let message = message_from(
            serde_json::from_str(&format!(
                r#"{{"seq":1,"type":"tool_use","input":{{"command":"{long}"}}}}"#
            ))
            .expect("a row"),
        );
        let command = message.command.expect("a command");
        assert_eq!((command.text.len(), command.cut), (255, true));
        let short = cut("x".repeat(256));
        assert!(!short.cut);
    }
}
