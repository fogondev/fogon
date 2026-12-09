use std::collections::HashSet;

use async_trait::async_trait;

use crate::factory::application::{OrchestratorError, StateError};
use crate::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use crate::metrics::domain::{
    ActivityQuery, ActivityRecord, BoardIssue, ChangeActor, IssueBatch, IssueCursor, IssueTimeline,
    Recipe, RemoteComment, RemoteIssue, RemoteRun, RunMessages, StoreOutcome, StoredComment,
    StoredRecipe, StoredRun, StoredRunMessages, Timeline,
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

    /// Every comment of an issue, as who wrote it, when, and what its header says; never its
    /// text. An issue with no comment list is an issue with no comments.
    ///
    /// # Errors
    /// Any [`OrchestratorError`] but a missing comment list; a collection stops at the first one.
    async fn comments(
        &self,
        issue: &RemoteId,
    ) -> Result<Collected<RemoteComment>, OrchestratorError>;

    /// The messages of a run that is over, reduced to counts and the guard's refusal lines;
    /// nothing else of any message is returned. A run whose messages are gone is
    /// [`RunMessages::unreadable`], not an error.
    ///
    /// # Errors
    /// Any other [`OrchestratorError`]; a collection stops at the first one.
    async fn run_message_stats(&self, run: &RemoteId) -> Result<RunMessages, OrchestratorError>;
}

/// Port to where the recipes of the runs are written: the host (`~/.fogon/run/recipes`), outside
/// every sandbox. Read only.
pub trait RecipeSource: Send + Sync {
    /// The recipe of a run. A recipe that is missing, unreadable, too big, not a plain file, not
    /// `fogon.recipe/v1` or not valid is none: it is never an error, so it never stops a
    /// collection.
    fn recipe(&self, run: &RemoteId) -> Option<Recipe>;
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

    /// Who made each stored status change of the scope (the changes whose actor is known).
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn change_actors(&self, scope: &StateScope) -> Result<Vec<ChangeActor>, StateError>;

    /// The comments written in `[since, until)`, oldest first.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn comments_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredComment>, StateError>;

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

    /// The runs of an issue whose messages were read (readable or not), so they are not read
    /// again.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn message_runs(
        &self,
        scope: &StateScope,
        issue: &RemoteId,
    ) -> Result<HashSet<RemoteId>, StateError>;

    /// The counts and guard refusals of the runs whose start (else creation) is in
    /// `[since, until)` and whose messages could be read.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn run_messages_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRunMessages>, StateError>;

    /// The stored status changes of every issue of the scope that has any, each issue's changes
    /// in time order.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn timelines(&self, scope: &StateScope) -> Result<Vec<IssueTimeline>, StateError>;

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

    /// The runs created at or after `created_since` that have no recipe stored.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn runs_without_recipe(
        &self,
        scope: &StateScope,
        created_since: Timestamp,
    ) -> Result<Vec<RemoteId>, StateError>;

    /// Stores the recipe of each run that has none yet (a stored recipe is never replaced), with
    /// its role and brigade keys. Returns how many runs it filled.
    ///
    /// # Errors
    /// When the store cannot be written.
    async fn store_recipes(
        &self,
        scope: &StateScope,
        recipes: &[(RemoteId, Recipe)],
    ) -> Result<u64, StateError>;

    /// The recipes of the runs whose start (else creation) is in `[since, until)`; a run with no
    /// recipe is not listed.
    ///
    /// # Errors
    /// When the store cannot be read.
    async fn recipes_between(
        &self,
        scope: &StateScope,
        since: Timestamp,
        until: Timestamp,
    ) -> Result<Vec<StoredRecipe>, StateError>;
}
