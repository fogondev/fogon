//! `report_problem` (D103): the one tool an agent in an unattended run has to say that its task or
//! its environment is broken. It is served by the same MCP server as the memory tools, so it
//! reaches the host through the sandbox bridge, which fixes the project (D105): the agent cannot
//! report into another project's list.
//!
//! The answer is the same fixed acknowledgment every time. The report goes to the state database
//! (`--state-db`), where `fogond` lists it for a person.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_brasa::{EnvRun, RunSource};
use fogon_core::problem::application::ProblemStore;
use fogon_core::problem::domain::{ACK, Kind, MAX_DETAILS, MAX_SUMMARY, NewProblem};
use fogon_sqlite::SqliteStateStore;
use rmcp::model::{CallToolResult, ContentBlock, JsonObject, Tool};
use serde::Deserialize;
use serde_json::json;

/// The name of the tool.
pub(crate) const TOOL: &str = "report_problem";

/// What the agent reads. It names what to report, what never to include and what to expect: the
/// reason is given so the agent can decide for itself (D98).
const DESCRIPTION: &str = "Report that your task or its environment is broken in a way you cannot fix yourself: a credential that no longer works, a file the task needs that is missing, a tool that fails or fails in silence, or a task that cannot be done as written. Name what is broken, in one line, and where (the tool, the path, the service). Never include secret values (tokens, passwords, keys) or the contents of files: a person reads the report later and it is kept. Report each problem once, then carry on with whatever it does not block. Nobody answers during an unattended run; you always get the same acknowledgment.";

/// What an agent adds to the server's instructions.
pub(crate) const INSTRUCTIONS: &str = "If something you cannot fix is broken (a credential, a missing file, a tool that fails in silence), call `report_problem` once and carry on with what you can do. Never put secrets or file contents in a report.";

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Input {
    kind: String,
    summary: String,
    details: Option<String>,
}

/// The tool, for `tools/list`.
pub(crate) fn tool() -> Tool {
    let kinds: Vec<&str> = Kind::ALL.map(Kind::id).into();
    let schema = json!({
        "type": "object",
        "properties": {
            "kind": {
                "type": "string",
                "enum": kinds,
                "description": "What is broken: credential (a token or login that does not work), missing_file (a file or directory the task needs is not there), tool_failure (a tool that fails or returns nothing or something wrong), environment (the machine, network or toolchain is not what the task needs), task_unclear (the task cannot be done as written), other."
            },
            "summary": {
                "type": "string",
                "minLength": 1,
                "maxLength": MAX_SUMMARY,
                "description": "One line: what is broken and where. No secret values."
            },
            "details": {
                "type": "string",
                "maxLength": MAX_DETAILS,
                "description": "Optional: what you tried and what you saw. No secret values and no file contents."
            }
        },
        "required": ["kind", "summary"],
        "additionalProperties": false
    });
    let serde_json::Value::Object(schema) = schema else {
        unreachable!("an object literal")
    };
    Tool::new(TOOL, DESCRIPTION, std::sync::Arc::new(schema))
}

/// Where the reports go and who reports.
pub(crate) struct Reporter {
    /// The project of the agent: fixed by the host, never by a tool argument.
    project: String,
    /// The state database; none when the install did not give one.
    state_db: Option<PathBuf>,
    runs: Box<dyn RunSource>,
}

impl Reporter {
    pub(crate) fn new(project: &str, state_db: Option<PathBuf>) -> Self {
        Self::with_runs(project, state_db, Box::new(EnvRun))
    }

    pub(crate) fn with_runs(
        project: &str,
        state_db: Option<PathBuf>,
        runs: Box<dyn RunSource>,
    ) -> Self {
        Self {
            project: project.to_owned(),
            state_db,
            runs,
        }
    }

    /// Handles one call. The acknowledgment is the same for every report that was kept; a report
    /// that could not be kept says so, so the agent does not believe a person will read it.
    pub(crate) async fn call(&self, arguments: Option<JsonObject>) -> CallToolResult {
        match self.record(arguments).await {
            Ok(()) => CallToolResult::success(vec![ContentBlock::text(ACK)]),
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        }
    }

    async fn record(&self, arguments: Option<JsonObject>) -> Result<(), String> {
        let input: Input =
            serde_json::from_value(serde_json::Value::Object(arguments.unwrap_or_default()))
                .map_err(|error| format!("report_problem: {error}"))?;
        let at = now_millis();
        let run = self
            .runs
            .current()
            .ok()
            .map(|run| run.task_id.as_str().to_owned());
        let report = NewProblem::clean(
            &self.project,
            &input.kind,
            &input.summary,
            input.details.as_deref(),
            run.as_deref(),
            at,
        )
        .map_err(|error| format!("report_problem: {error}"))?;
        let Some(path) = &self.state_db else {
            return Err("report_problem: this install keeps no problem reports (no --state-db); say what is broken in your final message instead".to_owned());
        };
        let store = SqliteStateStore::open(path).await.map_err(|error| {
            format!("report_problem: the report could not be kept ({error}); say what is broken in your final message instead")
        })?;
        store.record_problem(&report).await.map_err(|error| {
            format!("report_problem: the report could not be kept ({error}); say what is broken in your final message instead")
        })?;
        Ok(())
    }
}

fn now_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

    use fogon_brasa::RunAccess;
    use fogon_core::problem::domain::Status;
    use serde_json::{Value, json};

    use super::*;

    struct NoRun;
    impl RunSource for NoRun {
        fn current(&self) -> Result<RunAccess, String> {
            Err("no run".to_owned())
        }
    }

    fn args(value: &Value) -> Option<JsonObject> {
        value.as_object().cloned()
    }

    fn text(result: &CallToolResult) -> String {
        serde_json::to_value(&result.content).unwrap()[0]["text"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    async fn stored(
        path: &std::path::Path,
    ) -> Vec<fogon_core::problem::application::StoredProblem> {
        let store = SqliteStateStore::open(path).await.unwrap();
        store.problems(None, None).await.unwrap()
    }

    #[test]
    fn the_description_says_what_to_report_never_to_send_secrets_and_that_nobody_answers() {
        let tool = tool();
        let description = tool.description.as_deref().unwrap();
        for needle in [
            "credential",
            "missing",
            "fails in silence",
            "Name what is broken",
            "Never include secret values",
            "contents of files",
            "Nobody answers",
        ] {
            assert!(description.contains(needle), "missing: {needle}");
        }
        let schema = Value::Object((*tool.input_schema).clone());
        assert_eq!(schema["required"], json!(["kind", "summary"]));
        assert_eq!(schema["properties"]["kind"]["enum"][0], "credential");
        assert_eq!(
            schema["properties"]["kind"]["enum"]
                .as_array()
                .unwrap()
                .len(),
            6
        );
    }

    #[tokio::test]
    async fn every_kept_report_gets_the_same_acknowledgment_and_is_stored_for_the_project() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let reporter = Reporter::with_runs("shop", Some(db.clone()), Box::new(NoRun));
        let first = reporter
            .call(args(
                &json!({"kind": "credential", "summary": "GitHub token expired"}),
            ))
            .await;
        let second = reporter
            .call(args(
                &json!({"kind": "missing_file", "summary": "no .env", "details": "looked in /w"}),
            ))
            .await;
        assert_eq!(first.is_error, Some(false));
        assert_eq!(text(&first), ACK);
        assert_eq!(text(&second), ACK);
        let problems = stored(&db).await;
        assert_eq!(problems.len(), 2);
        assert!(
            problems
                .iter()
                .all(|p| p.project == "shop" && p.status == Status::Open)
        );
    }

    #[tokio::test]
    async fn a_repeat_is_counted_not_stored_twice_and_answers_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let reporter = Reporter::with_runs("shop", Some(db.clone()), Box::new(NoRun));
        let a = reporter
            .call(args(
                &json!({"kind": "tool_failure", "summary": "gh returns nothing."}),
            ))
            .await;
        let b = reporter
            .call(args(
                &json!({"kind": "tool_failure", "summary": "GH returns   nothing"}),
            ))
            .await;
        assert_eq!(text(&a), text(&b));
        let problems = stored(&db).await;
        assert_eq!(problems.len(), 1);
        assert_eq!(problems[0].count, 2);
    }

    #[tokio::test]
    async fn the_project_comes_from_the_host_and_an_argument_naming_another_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let reporter = Reporter::with_runs("shop", Some(db.clone()), Box::new(NoRun));
        let refused = reporter
            .call(args(
                &json!({"kind": "other", "summary": "x", "project": "blog"}),
            ))
            .await;
        assert_eq!(refused.is_error, Some(true));
        assert_eq!(stored(&db).await.len(), 0);
    }

    #[tokio::test]
    async fn secrets_in_a_report_are_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let reporter = Reporter::with_runs("shop", Some(db.clone()), Box::new(NoRun));
        reporter
            .call(args(&json!({
                "kind": "credential",
                "summary": "push rejected",
                "details": format!("token {}{} was rejected", "ghp", "_abcdefghijklmnopqrstuvwxyz0123456789")
            })))
            .await;
        let problem = &stored(&db).await[0];
        assert!(!problem.details.as_deref().unwrap().contains("ghp_"));
    }

    #[tokio::test]
    async fn a_bad_kind_an_empty_summary_or_no_state_database_is_an_error_not_an_acknowledgment() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("state.db");
        let reporter = Reporter::with_runs("shop", Some(db.clone()), Box::new(NoRun));
        for bad in [
            json!({"kind": "secret", "summary": "x"}),
            json!({"kind": "other", "summary": "  "}),
            json!({"kind": "other"}),
        ] {
            let result = reporter.call(args(&bad)).await;
            assert_eq!(result.is_error, Some(true), "{bad}");
            assert_ne!(text(&result), ACK);
        }
        assert!(!db.exists() || stored(&db).await.is_empty());
        let unset = Reporter::with_runs("shop", None, Box::new(NoRun));
        let result = unset
            .call(args(&json!({"kind": "other", "summary": "x"})))
            .await;
        assert_eq!(result.is_error, Some(true));
        assert!(text(&result).contains("final message"));
    }
}
