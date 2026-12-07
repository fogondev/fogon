//! [`IssueWakeups`] over Multica's issue wakeups (D71), with the run's own credential.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::IssueWakeups;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;

use crate::sync::{encode, uuid_text};
use crate::{MAX_LIST_BYTES, MulticaOrchestrator};

const WAKEUPS: &str = "/api/issues/{id}/wakeups";

type Result<T> = std::result::Result<T, OrchestratorError>;

/// The part of a listed wakeup Fogón reads.
#[derive(Deserialize)]
struct WakeupRow {
    agent_id: Option<String>,
    #[serde(default)]
    condition: Option<Condition>,
}

#[derive(Deserialize)]
struct Condition {
    #[serde(rename = "type")]
    kind: Option<String>,
    field: Option<String>,
    value: Option<serde_json::Value>,
}

impl WakeupRow {
    fn waits(&self, agent: &str, status: &str) -> bool {
        let Some(condition) = &self.condition else {
            return false;
        };
        self.agent_id
            .as_deref()
            .is_some_and(|a| a.eq_ignore_ascii_case(agent))
            && condition.kind.as_deref() == Some("issue_field")
            && condition.field.as_deref() == Some("status")
            && condition.value.as_ref().and_then(|v| v.as_str()) == Some(status)
    }
}

#[async_trait]
impl IssueWakeups for MulticaOrchestrator {
    async fn waits_for_status(
        &self,
        issue: &RemoteId,
        agent: &RemoteId,
        status: &str,
    ) -> Result<bool> {
        let path = WAKEUPS.replace("{id}", uuid_text(issue.as_str())?);
        let agent = uuid_text(agent.as_str())?;
        let sent = self.call(Method::GET, WAKEUPS, &path, None).await?;
        let rows: Vec<WakeupRow> = self.read(sent, MAX_LIST_BYTES).await?;
        Ok(rows.iter().any(|row| row.waits(agent, status)))
    }

    async fn wake_at_status(
        &self,
        issue: &RemoteId,
        agent: &RemoteId,
        status: &str,
        instruction: &str,
    ) -> Result<()> {
        let path = WAKEUPS.replace("{id}", uuid_text(issue.as_str())?);
        let body = encode(&json!({
            "agent_id": uuid_text(agent.as_str())?,
            "condition": {"type": "issue_field", "field": "status", "value": status},
            "instruction": instruction,
            "kind": "event",
            "mode": "once",
            "timezone": "UTC",
        }))?;
        self.call(Method::POST, WAKEUPS, &path, Some(body))
            .await
            .map(drop)
    }
}
