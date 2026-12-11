use async_trait::async_trait;

use crate::factory::application::StateError;
use crate::factory::domain::{StateScope, Timestamp};
use crate::metrics::domain::{ActivityQuery, ActivityRecord, BoardIssue, IssueTimeline, StoredRun};

/// Port to where metrics are kept: the work of the orchestrator.
#[async_trait]
pub trait MetricsStore: Send + Sync {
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

    /// The issues of the scope with their runs, as the service board needs them (no usage),
    /// bounded to live work and `window_start` onward. Runs: those in flight, those that ended
    /// (else started, else were created) at or after `window_start`, and each agent's latest.
    /// Issues: those not closed, those with a status change at or after `window_start`, and
    /// those with a run in the set above. Each issue carries only its runs in the set.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn board(
        &self,
        scope: &StateScope,
        window_start: Timestamp,
    ) -> Result<Vec<BoardIssue>, StateError>;

    /// The status changes of exactly the issues [`MetricsStore::board`] returns for the same
    /// `window_start`, each issue's changes in time order.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn board_timelines(
        &self,
        scope: &StateScope,
        window_start: Timestamp,
    ) -> Result<Vec<IssueTimeline>, StateError>;

    /// One page of the activity: the runs of the query's projects that match it, newest
    /// `created_at` first (then the larger row id), at most `limit + 1` of them (the extra one
    /// only tells that there is a next page).
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn activity(
        &self,
        scope: &StateScope,
        query: &ActivityQuery,
    ) -> Result<Vec<ActivityRecord>, StateError>;
}
