use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::work::domain::TicketKey;

/// Why the workspace could not be made ready.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct WorkspaceError(pub String);

/// The ticket's working directory, which persists between its turns (D127):
/// `<runtime root>/work/<project>/<KEY>/`.
#[must_use]
pub fn workdir(root: &Path, project: &str, ticket: &TicketKey) -> PathBuf {
    root.join("work").join(project).join(ticket.to_string())
}

/// Prepares the directory a turn runs in, outside the agent's isolation: it exists and holds a
/// clone of every repository of the project that was missing.
#[async_trait]
pub trait Workspace: Send + Sync {
    /// The ticket's working directory, ready for the agent.
    ///
    /// # Errors
    /// [`WorkspaceError`] when it cannot be made (the run fails, nothing is launched).
    async fn prepare(&self, project: &str, ticket: &TicketKey) -> Result<PathBuf, WorkspaceError>;
}
