use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::work::domain::{AgentName, TicketKey};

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

/// The working directory of a ticket worked by an agent (D141): `<runtime root>/work/<project>/
/// <agent>/<KEY>/`, so two agents on the same ticket key (a reassigned ticket) never share a
/// directory. A ticket with no agent (a row from before agents) keeps the layout of [`workdir`].
/// Like it, the path stays under the runtime's own root, outside `~/.fogon`.
#[must_use]
pub fn workdir_for(
    root: &Path,
    project: &str,
    agent: Option<&AgentName>,
    ticket: &TicketKey,
) -> PathBuf {
    match agent {
        Some(agent) => root
            .join("work")
            .join(project)
            .join(agent.as_str())
            .join(ticket.to_string()),
        None => workdir(root, project, ticket),
    }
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

    /// The directory of a ticket worked by `agent` ([`workdir_for`]). A workspace that does not
    /// tell agents apart answers as [`prepare`](Self::prepare) does.
    ///
    /// # Errors
    /// [`WorkspaceError`] when it cannot be made (the run fails, nothing is launched).
    async fn prepare_for(
        &self,
        project: &str,
        _agent: Option<&AgentName>,
        ticket: &TicketKey,
    ) -> Result<PathBuf, WorkspaceError> {
        self.prepare(project, ticket).await
    }
}
