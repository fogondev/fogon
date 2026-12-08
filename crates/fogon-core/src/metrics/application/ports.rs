use async_trait::async_trait;

use crate::factory::application::{OrchestratorError, StateError};
use crate::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    BoardIssue, IssueBatch, IssueCursor, IssueTimeline, RemoteIssue, RemoteRun, StoreOutcome,
    StoredRun, Timeline,
};

/// Records an adapter accepted, plus the records it refused. A refused record is named by its
/// orchestrator ID (or its position when it has none); its contents are never kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collected<T> {
    /// Valid records.
    pub items: Vec<T>,
    /// One warning per refused record.
    pub skipped: Vec<String>,
}

impl<T> Default for Collected<T> {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            skipped: Vec::new(),
        }
    }
}

/// Port to where usage lives: the orchestrator (`fogon-multica`). Read only.
#[async_trait]
pub trait UsageSource: Send + Sync {
    /// Every issue of a project (all pages), with its change markers.
    ///
    /// # Errors
    /// Any [`OrchestratorError`]; a collection stops at the first one.
    async fn issues(&self, project: &RemoteId)
    -> Result<Collected<RemoteIssue>, OrchestratorError>;

    /// Every run of an issue, with its usage.
    ///
    /// # Errors
    /// [`OrchestratorError::NotFound`] when the issue is gone; any other error stops collection.
    async fn runs(&self, issue: &RemoteId) -> Result<Collected<RemoteRun>, OrchestratorError>;

    /// The status changes of an issue, and whether the orchestrator cut its activity log.
    ///
    /// # Errors
    /// [`OrchestratorError::NotFound`] when the issue is gone; any other error stops collection.
    async fn status_changes(&self, issue: &RemoteId) -> Result<Timeline, OrchestratorError>;
}

/// Port to where metrics are kept: the state (`fogon-sqlite`).
#[async_trait]
pub trait MetricsStore: Send + Sync {
    /// The markers stored for every issue of the scope.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn issue_cursors(&self, scope: &StateScope) -> Result<Vec<IssueCursor>, StateError>;

    /// Stores one issue, its runs and their usage, and the issue's new markers, in one
    /// transaction. Storing the same data again changes nothing; a run's usage is replaced as a
    /// whole.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn store_issue(
        &self,
        scope: &StateScope,
        batch: IssueBatch,
    ) -> Result<StoreOutcome, StateError>;

    /// Gives `role` to the stored runs of that orchestrator agent that have none. Returns how
    /// many it changed.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn assign_role(
        &self,
        scope: &StateScope,
        agent: &RemoteId,
        role: Role,
    ) -> Result<u64, StateError>;

    /// The runs whose start (else creation) is in `[since, until)`, with their usage.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn runs_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRun>, StateError>;

    /// The stored status changes of every issue of the scope that has any, each issue's changes
    /// in time order.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn timelines(&self, scope: &StateScope) -> Result<Vec<IssueTimeline>, StateError>;

    /// Every issue of the scope with its runs, as the service board needs them (no usage).
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn board(&self, scope: &StateScope) -> Result<Vec<BoardIssue>, StateError>;
}
