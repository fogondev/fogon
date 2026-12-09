//! The run routing's reads and writes over the Multica REST API (contract 1.10.0, FOGO-186): the
//! run list of an issue and the two writes `fogond` makes with the human's token.
//!
//! The adapter checks every write again, whatever the caller did: a status other than `done`,
//! `cancelled`, `backlog` and `todo`, and only `fogon_rejects_<gate>` counters.

use async_trait::async_trait;
use fogon_core::factory::application::OrchestratorError;
use fogon_core::factory::domain::RemoteId;
use fogon_core::metrics::application::UsageSource;
use fogon_core::workflow::application::{GateIssues, RoutingWrites, RunRecord, RunSource};

use crate::MulticaOrchestrator;
use crate::sync::unexpected;

type Result<T> = std::result::Result<T, OrchestratorError>;

#[async_trait]
impl RunSource for MulticaOrchestrator {
    async fn issue_runs(&self, issue: &RemoteId) -> Result<Vec<RunRecord>> {
        let runs = UsageSource::runs(self, issue).await?;
        // A run the adapter could not read might be an active one: no answer is safer.
        if !runs.skipped.is_empty() {
            return Err(unexpected("a run of the issue could not be read"));
        }
        Ok(runs
            .items
            .into_iter()
            .map(|run| RunRecord {
                id: run.id,
                agent: run.agent,
                status: run.status.as_str().to_owned(),
                started: run.started_at.unwrap_or(run.created_at),
                completed: run.completed_at,
            })
            .collect())
    }
}

#[async_trait]
impl RoutingWrites for MulticaOrchestrator {
    async fn route_status(&self, issue: &RemoteId, status: &str) -> Result<()> {
        GateIssues::set_status(self, issue, status).await
    }

    async fn route_metadata(&self, issue: &RemoteId, key: &str, value: &str) -> Result<()> {
        GateIssues::set_metadata(self, issue, key, value).await
    }
}
