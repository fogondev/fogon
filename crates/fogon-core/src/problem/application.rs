//! The port where problem reports are kept.

use async_trait::async_trait;

use super::domain::{Kind, NewProblem, Status};
use crate::factory::application::StateError;

/// A problem as kept: the reports of one project, kind and summary while it was open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredProblem {
    /// The problem's UUID.
    pub id: String,
    /// The project of the agent that reported it.
    pub project: String,
    /// What is broken.
    pub kind: Kind,
    /// The summary of the first report.
    pub summary: String,
    /// The details of the last report that had any.
    pub details: Option<String>,
    /// The run of the last report, when known.
    pub run: Option<String>,
    /// How many reports it holds (at least 1).
    pub count: u32,
    /// The first report, Unix milliseconds.
    pub first_seen_at: i64,
    /// The last report, Unix milliseconds.
    pub last_seen_at: i64,
    /// Where it stands.
    pub status: Status,
    /// When a person resolved it.
    pub resolved_at: Option<i64>,
}

/// What recording a report did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The problem the report went to, new or not.
    pub problem: StoredProblem,
    /// Whether the report opened it.
    pub created: bool,
}

/// Where the reports live (the state database).
#[async_trait]
pub trait ProblemStore: Send + Sync {
    /// Keeps a report: it adds one to the open problem with the same project, kind and key, or
    /// opens a new one. One transaction, so two processes reporting at once never make two rows.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn record_problem(&self, report: &NewProblem) -> Result<Recorded, StateError>;

    /// The problems, open ones first, then by last report, newest first. `project` narrows them.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be read.
    async fn problems(
        &self,
        project: Option<&str>,
        status: Option<Status>,
    ) -> Result<Vec<StoredProblem>, StateError>;

    /// One problem.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be read.
    async fn problem(&self, id: &str) -> Result<Option<StoredProblem>, StateError>;

    /// Resolves an open problem; `false` when there is none with that id or it is not open.
    ///
    /// # Errors
    /// [`StateError`] when the state cannot be written.
    async fn resolve_problem(&self, id: &str, at: i64) -> Result<bool, StateError>;
}
