//! [`GateIssues`] over the Multica REST API, coded against contract 1.5.0: what the CI gate reads
//! and writes with its run's task token (D76).
//!
//! Only the fields the contract lists are read and sent. A metadata key outside the two the gate
//! may write is refused before any request.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::pass::application::IssueDone;
use fogon_core::workflow::application::{GateIssue, GateIssues, IssueThreads};
use fogon_core::workflow::domain::ci_gate::{Child, RejectsMetadata};
use fogon_core::workflow::domain::{IssueRef, IssueThread};
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::MAX_BODY_BYTES;
use crate::MulticaOrchestrator;
use crate::sync::{encode, unexpected, uuid_text};

type Result<T> = std::result::Result<T, OrchestratorError>;

const ISSUE: &str = "/api/issues/{id}";
const CHILDREN: &str = "/api/issues/{id}/children";
const COMMENTS: &str = "/api/issues/{id}/comments";
const METADATA: &str = "/api/issues/{id}/metadata/{key}";
/// The only metadata keys `fogon` writes: the D19 counters and where a blocked issue resumes.
const WRITABLE_KEYS: [&str; 5] = [
    "fogon_rejects_integration",
    "fogon_rejects_design_review",
    "fogon_rejects_security_review",
    "fogon_rejects_qa_review",
    "fogon_resume_status",
];
/// Statuses `fogon` never moves an issue to (N2 of the FOGO-174 design review).
const FORBIDDEN_STATUSES: [&str; 4] = ["done", "cancelled", "backlog", "todo"];

/// Whether `value` is what `key` takes: a status key for the resume status, a decimal 0 to 1000
/// for a counter.
fn metadata_value_ok(key: &str, value: &str) -> bool {
    if key == "fogon_resume_status" {
        return status_word(value);
    }
    !value.is_empty()
        && value.len() <= 4
        && value.bytes().all(|b| b.is_ascii_digit())
        && value.parse::<u16>().is_ok_and(|n| n <= 1000)
}

fn status_word(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}
/// Most characters of a comment (`CommentWrite`).
const MAX_COMMENT_BYTES: usize = 64 * 1024;

/// Whether `text` may be posted as a comment: not empty, at most 64 KiB. Shared by every comment
/// write (the gate's verdict, a reply to a note of the chat thread).
pub(crate) fn comment_text_ok(text: &str) -> bool {
    !text.is_empty() && text.len() <= MAX_COMMENT_BYTES
}

/// `listIssueChildren`: Multica answers `{"issues": [...]}` (contract 1.10.2); a bare array, as 1.5.0
/// assumed, is still read.
#[derive(Deserialize)]
#[serde(untagged)]
enum Children {
    Wrapped { issues: Vec<Row> },
    Bare(Vec<Row>),
}

#[derive(Deserialize)]
struct Row {
    id: String,
    identifier: String,
    #[serde(default)]
    status: String,
    project_id: Option<String>,
    metadata: Option<Value>,
}

/// `fogon_rejects_integration` of an issue's metadata.
fn rejects(metadata: Option<&Value>) -> RejectsMetadata {
    rejects_of(metadata, "fogon_rejects_integration")
}

/// The `key` counter of an issue's metadata.
pub(crate) fn rejects_of(metadata: Option<&Value>, key: &str) -> RejectsMetadata {
    let map: Option<&Map<String, Value>> = match metadata {
        None | Some(Value::Null) => return RejectsMetadata::Missing,
        Some(Value::Object(map)) => Some(map),
        Some(_) => None,
    };
    match map.and_then(|m| m.get(key)) {
        None => {
            if map.is_some() {
                RejectsMetadata::Missing
            } else {
                RejectsMetadata::Other
            }
        }
        Some(Value::Number(n)) => n
            .as_u64()
            .map_or(RejectsMetadata::Other, RejectsMetadata::Number),
        Some(Value::String(text)) => RejectsMetadata::Text(text.clone()),
        Some(_) => RejectsMetadata::Other,
    }
}

impl MulticaOrchestrator {
    async fn put_issue(&self, issue: &RemoteId, body: &Value) -> Result<()> {
        let path = ISSUE.replace("{id}", uuid_text(issue.as_str())?);
        self.call(Method::PUT, ISSUE, &path, Some(encode(body)?))
            .await
            .map(drop)
    }
}

#[async_trait]
impl GateIssues for MulticaOrchestrator {
    async fn run_issue(&self, agent: &RemoteId, run: &RemoteId) -> Result<IssueRef> {
        IssueThreads::run_issue(self, agent, run).await
    }

    async fn issue(&self, id: &RemoteId) -> Result<GateIssue> {
        let path = ISSUE.replace("{id}", uuid_text(id.as_str())?);
        let sent = self.call(Method::GET, ISSUE, &path, None).await?;
        let row: Row = self.read(sent, MAX_BODY_BYTES).await?;
        if !row.id.eq_ignore_ascii_case(id.as_str()) {
            return Err(unexpected("GET /api/issues/{id} returned another issue"));
        }
        let remote = |text: &str| {
            RemoteId::new(text).map_err(|_| unexpected("Multica returned an invalid issue ID"))
        };
        Ok(GateIssue {
            id: remote(&row.id)?,
            key: row.identifier,
            status: row.status,
            project_id: row.project_id,
            rejects: rejects(row.metadata.as_ref()),
        })
    }

    async fn children(&self, id: &RemoteId) -> Result<Vec<Child>> {
        let path = CHILDREN.replace("{id}", uuid_text(id.as_str())?);
        let sent = self.call(Method::GET, CHILDREN, &path, None).await?;
        let rows = match self.read(sent, MAX_BODY_BYTES).await? {
            Children::Wrapped { issues } | Children::Bare(issues) => issues,
        };
        Ok(rows
            .into_iter()
            .map(|row| Child {
                key: row.identifier,
                status: row.status,
                kind: row
                    .metadata
                    .as_ref()
                    .and_then(|m| m.get("fogon_kind"))
                    .and_then(Value::as_str)
                    .map(str::to_owned),
            })
            .collect())
    }

    async fn thread(&self, id: &RemoteId) -> Result<IssueThread> {
        IssueThreads::thread(self, id).await
    }

    async fn post_comment(&self, id: &RemoteId, text: &str) -> Result<()> {
        if !comment_text_ok(text) {
            return Err(unexpected(
                "a comment is empty or over 64 KiB; nothing was sent",
            ));
        }
        let path = COMMENTS.replace("{id}", uuid_text(id.as_str())?);
        let body = encode(&json!({ "content": text }))?;
        self.call(Method::POST, COMMENTS, &path, Some(body))
            .await
            .map(drop)
    }

    async fn set_status(&self, id: &RemoteId, status: &str) -> Result<()> {
        if !status_word(status) || FORBIDDEN_STATUSES.contains(&status) {
            return Err(unexpected("a status is not allowed; nothing was sent"));
        }
        self.put_issue(id, &json!({ "status": status })).await
    }

    async fn set_metadata(&self, id: &RemoteId, key: &str, value: &str) -> Result<()> {
        if !WRITABLE_KEYS.contains(&key) || !metadata_value_ok(key, value) {
            return Err(unexpected(
                "a metadata key or value is not allowed; nothing was sent",
            ));
        }
        let path = METADATA
            .replace("{id}", uuid_text(id.as_str())?)
            .replace("{key}", key);
        let body = encode(&json!({ "value": value }))?;
        self.call(Method::PUT, METADATA, &path, Some(body))
            .await
            .map(drop)
    }

    async fn assign_agent(&self, id: &RemoteId, agent: &RemoteId) -> Result<()> {
        let agent = uuid_text(agent.as_str())?;
        let body = json!({ "assignee_type": "agent", "assignee_id": agent });
        self.put_issue(id, &body).await
    }
}

/// The human's merge (W4): the one write that moves an issue to `done`, which [`GateIssues`]
/// refuses to every agent's run.
#[async_trait]
impl IssueDone for MulticaOrchestrator {
    async fn mark_done(&self, issue: &RemoteId) -> Result<()> {
        self.put_issue(issue, &json!({ "status": "done" })).await
    }
}
