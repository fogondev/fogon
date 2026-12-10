//! [`RefusalSource`] over the Multica REST API (`listTaskMessages`, contract 1.7.0): the guard's
//! refusals of a run, for the approval cards (D59, part AP1).
//!
//! Only a `tool_result` whose whole `output` (minus one trailing newline) starts like the guard's
//! line is kept, paired by `call_id` with the `command` of the `Bash` call it answers (up to
//! 16 KiB). Every other output and every other field is skipped by the parser and never kept,
//! logged or returned.

use std::collections::HashMap;

use async_trait::async_trait;
use fogon_core::approval::application::{GuardRefusal, RefusalRead, RefusalSource};
use fogon_core::approval::domain::MAX_COMMAND_BYTES;
use fogon_core::factory::domain::RemoteId;
use fogon_core::line::application::LineError;
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;
use serde_json::value::RawValue;

use crate::MulticaOrchestrator;
use crate::line::{MAX_MESSAGES_BYTES, TASK_MESSAGES};
use crate::sync::uuid_text;

/// What a refusal's output starts with.
const START: &str = "PreToolUse:Bash hook error: [";
/// The longest output kept as a candidate: the guard's line holds two paths and one reason.
const MAX_OUTPUT: usize = 4 * 1024;

#[derive(Deserialize)]
struct Row {
    seq: u64,
    #[serde(rename = "type")]
    kind: String,
    tool: Option<String>,
    call_id: Option<String>,
    output: Option<Value>,
    input: Option<Value>,
}

/// A result that starts like the guard's line, before its call is found.
struct Candidate {
    seq: u64,
    call_id: Option<String>,
    output: String,
}

fn cut(mut command: String) -> String {
    if command.len() > MAX_COMMAND_BYTES {
        let mut end = MAX_COMMAND_BYTES;
        while !command.is_char_boundary(end) {
            end -= 1;
        }
        command.truncate(end);
    }
    command
}

/// The rows of an answer that parse, sorted by sequence number.
fn parse(rows: &[Box<RawValue>]) -> Vec<Row> {
    let mut parsed: Vec<Row> = rows
        .iter()
        .filter_map(|raw| serde_json::from_str::<Row>(raw.get()).ok())
        .collect();
    parsed.sort_by_key(|row| row.seq);
    parsed.dedup_by_key(|row| row.seq);
    parsed
}

/// The `Bash` calls of `rows` by call id, with their command.
fn commands(rows: &[Row]) -> HashMap<String, String> {
    rows.iter()
        .filter(|row| row.kind == "tool_use" && row.tool.as_deref() == Some("Bash"))
        .filter_map(|row| {
            let command = row.input.as_ref()?.get("command")?.as_str()?;
            Some((row.call_id.clone()?, cut(command.to_owned())))
        })
        .collect()
}

fn candidates(rows: &[Row], after: u64) -> Vec<Candidate> {
    rows.iter()
        .filter(|row| row.seq > after && row.kind == "tool_result")
        .filter_map(|row| {
            let Some(Value::String(output)) = &row.output else {
                return None;
            };
            let whole = output.strip_suffix('\n').unwrap_or(output);
            (whole.len() <= MAX_OUTPUT && whole.starts_with(START)).then(|| Candidate {
                seq: row.seq,
                call_id: row.call_id.clone(),
                output: whole.to_owned(),
            })
        })
        .collect()
}

impl MulticaOrchestrator {
    async fn task_rows(&self, run: &RemoteId, since: u64) -> Result<Vec<Row>, LineError> {
        let line_error = |error: &fogon_core::factory::application::OrchestratorError| {
            if matches!(
                error,
                fogon_core::factory::application::OrchestratorError::NotFound
            ) {
                LineError::NotFound
            } else {
                LineError::Failed
            }
        };
        let id = uuid_text(run.as_str()).map_err(|e| line_error(&e))?;
        let path = format!("{}?since={since}", TASK_MESSAGES.replace("{id}", id));
        let sent = self
            .call(Method::GET, TASK_MESSAGES, &path, None)
            .await
            .map_err(|e| line_error(&e))?;
        let rows: Vec<Box<RawValue>> = self
            .read(sent, MAX_MESSAGES_BYTES)
            .await
            .map_err(|e| line_error(&e))?;
        Ok(parse(&rows))
    }
}

#[async_trait]
impl RefusalSource for MulticaOrchestrator {
    async fn guard_refusals(&self, run: &RemoteId, after: u64) -> Result<RefusalRead, LineError> {
        let rows = self.task_rows(run, after).await?;
        let last_seq = rows
            .iter()
            .map(|row| row.seq)
            .filter(|seq| *seq > after)
            .max();
        let found = candidates(&rows, after);
        let mut by_call = commands(&rows);
        // The call may have been read in an earlier cycle: ask for the run from its start, once.
        if found.iter().any(|c| {
            c.call_id
                .as_ref()
                .is_some_and(|id| !by_call.contains_key(id))
        }) {
            by_call.extend(commands(&self.task_rows(run, 0).await?));
        }
        let refusals = found
            .into_iter()
            .filter_map(|candidate| {
                let command = by_call.get(candidate.call_id.as_deref()?)?.clone();
                Some(GuardRefusal {
                    seq: candidate.seq,
                    output: candidate.output,
                    command,
                })
            })
            .collect();
        Ok(RefusalRead { last_seq, refusals })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(json: &str) -> Vec<Row> {
        parse(&serde_json::from_str::<Vec<Box<RawValue>>>(json).expect("an array"))
    }

    #[test]
    fn only_the_guards_whole_line_is_a_candidate_and_pairs_by_call_id() {
        let body = r#"[
            {"seq":1,"type":"tool_use","tool":"Bash","call_id":"c1","input":{"command":"pnpm add zod"}},
            {"seq":2,"type":"tool_result","tool":"Bash","call_id":"c1",
             "output":"PreToolUse:Bash hook error: [g guard --policy p]: fogon policy (developer): x\n"},
            {"seq":3,"type":"tool_result","call_id":"c2","output":"other text"},
            {"seq":4,"type":"tool_result","call_id":"c3","output":{"not":"text"}},
            {"seq":5,"type":"tool_use","tool":"Read","call_id":"c4","input":{"command":"ignored"}},
            {"seq":6,"type":"tool_result","call_id":"c5","output":"grep: PreToolUse:Bash hook error: [x"}
        ]"#;
        let all = rows(body);
        let found = candidates(&all, 0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].seq, 2);
        assert!(!found[0].output.ends_with('\n'));
        let by_call = commands(&all);
        assert_eq!(by_call.len(), 1, "only Bash calls");
        assert_eq!(by_call["c1"], "pnpm add zod");
        assert!(candidates(&all, 2).is_empty(), "after the cursor");
    }

    #[test]
    fn a_command_is_cut_to_16_kib_on_a_character_boundary() {
        let long = format!("{}é", "a".repeat(MAX_COMMAND_BYTES - 1));
        let cut = cut(long);
        assert_eq!(cut.len(), MAX_COMMAND_BYTES - 1);
    }
}
