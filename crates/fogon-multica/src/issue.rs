//! What the human's merge needs of an issue (W4): its live status, and the one move to `done`.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::pass::application::IssueDone;
use reqwest::Method;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::MAX_BODY_BYTES;
use crate::MulticaOrchestrator;
use crate::sync::{encode, unexpected, uuid_text};

type Result<T> = std::result::Result<T, OrchestratorError>;

const ISSUE: &str = "/api/issues/{id}";

#[derive(Deserialize)]
struct Row {
    id: String,
    #[serde(default)]
    status: String,
}

impl MulticaOrchestrator {
    /// The live status of an issue (`GET /api/issues/{id}`).
    ///
    /// # Errors
    /// [`OrchestratorError`] when Multica does not answer with that issue.
    pub async fn issue_status(&self, id: &RemoteId) -> Result<String> {
        let path = ISSUE.replace("{id}", uuid_text(id.as_str())?);
        let sent = self.call(Method::GET, ISSUE, &path, None).await?;
        let row: Row = self.read(sent, MAX_BODY_BYTES).await?;
        if !row.id.eq_ignore_ascii_case(id.as_str()) {
            return Err(unexpected("GET /api/issues/{id} returned another issue"));
        }
        Ok(row.status)
    }

    async fn put_issue(&self, issue: &RemoteId, body: &Value) -> Result<()> {
        let path = ISSUE.replace("{id}", uuid_text(issue.as_str())?);
        self.call(Method::PUT, ISSUE, &path, Some(encode(body)?))
            .await
            .map(drop)
    }
}

/// The human's merge (W4): the one write that moves an issue to `done`.
#[async_trait]
impl IssueDone for MulticaOrchestrator {
    async fn mark_done(&self, issue: &RemoteId) -> Result<()> {
        self.put_issue(issue, &json!({ "status": "done" })).await
    }
}
