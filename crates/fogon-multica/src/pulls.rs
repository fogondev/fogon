//! [`LinkedPrs`] over the Multica REST API, coded against contract 1.8.0 (`listIssuePullRequests`).
//!
//! Only the five fields of `LinkedPullRequest` are read. A row whose provider is not `github`, or
//! whose owner, name or number fail the contract's patterns, is dropped and counted: it is not an
//! error. `html_url` and every other field are skipped by the parser and never kept.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::pass::application::{LinkedList, LinkedPrs, LinkedPrsError};
use fogon_core::pass::domain::LinkedRow;
use reqwest::Method;
use serde::Deserialize;
use serde_json::value::RawValue;

use crate::MulticaOrchestrator;
use crate::sync::uuid_text;

const PULL_REQUESTS: &str = "/api/issues/{id}/pull-requests";
/// The largest number GitHub returns as a JSON number.
const MAX_NUMBER: u64 = (1 << 53) - 1;

#[derive(Deserialize)]
struct Answer {
    pull_requests: Vec<Box<RawValue>>,
}

#[derive(Deserialize)]
struct Row {
    provider: String,
    repo_owner: String,
    repo_name: String,
    number: u64,
    state: String,
}

fn part_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn error_of(error: &OrchestratorError) -> LinkedPrsError {
    match error {
        OrchestratorError::NotFound => LinkedPrsError::NotFound,
        _ => LinkedPrsError::Failed,
    }
}

/// The well-formed rows of an answer and how many were dropped.
fn rows_from(raw: &[Box<RawValue>]) -> LinkedList {
    let mut list = LinkedList::default();
    for item in raw {
        let row = serde_json::from_str::<Row>(item.get()).ok().filter(|row| {
            row.provider == "github"
                && part_ok(&row.repo_owner)
                && part_ok(&row.repo_name)
                && (1..=MAX_NUMBER).contains(&row.number)
        });
        match row {
            Some(row) => list.rows.push(LinkedRow {
                provider: row.provider,
                owner: row.repo_owner,
                name: row.repo_name,
                number: row.number,
                state: row.state,
            }),
            None => list.dropped += 1,
        }
    }
    list
}

#[async_trait]
impl LinkedPrs for MulticaOrchestrator {
    async fn linked(&self, issue: &RemoteId) -> Result<LinkedList, LinkedPrsError> {
        let id = uuid_text(issue.as_str()).map_err(|e| error_of(&e))?;
        let path = PULL_REQUESTS.replace("{id}", id);
        let sent = self
            .call(Method::GET, PULL_REQUESTS, &path, None)
            .await
            .map_err(|e| error_of(&e))?;
        let answer: Answer = self
            .read(sent, crate::MAX_BODY_BYTES)
            .await
            .map_err(|e| error_of(&e))?;
        Ok(rows_from(&answer.pull_requests))
    }
}
