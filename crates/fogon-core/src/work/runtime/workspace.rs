use std::path::{Path, PathBuf};

use async_trait::async_trait;

use crate::work::domain::{AgentName, ConversationId, TicketKey};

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

/// The working directory of a conversation (S9): `<runtime root>/work/<project>/<agent>/talk-<id>/`.
/// It is under the project's folder, the one a sandbox mounts, and apart from every ticket's.
#[must_use]
pub fn talk_workdir(
    root: &Path,
    project: &str,
    agent: Option<&AgentName>,
    conversation: &ConversationId,
) -> PathBuf {
    let base = root.join("work").join(project);
    let base = match agent {
        Some(agent) => base.join(agent.as_str()),
        None => base,
    };
    base.join(format!("talk-{conversation}"))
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

    /// The names of the files of a checkout that tell its stack (lockfiles and manifests, such as
    /// `Cargo.lock` or `pnpm-lock.yaml`), looked for a couple of levels down; the egress allowlist
    /// takes the package registries from them. A workspace that cannot look finds none.
    fn stack_files(&self, dir: &Path) -> Vec<String> {
        let _ = dir;
        Vec::new()
    }

    /// The directory of a conversation ([`talk_workdir`]), with a checkout of the default branch
    /// of every repository of the project, fetched now: a conversation reads what is on the
    /// default branch today, never a ticket's branch. A workspace that cannot do it refuses.
    ///
    /// # Errors
    /// [`WorkspaceError`] when it cannot be made (the turn fails, nothing is launched).
    async fn prepare_talk(
        &self,
        project: &str,
        agent: Option<&AgentName>,
        conversation: &ConversationId,
    ) -> Result<PathBuf, WorkspaceError> {
        let _ = (project, agent, conversation);
        Err(WorkspaceError(
            "this workspace cannot prepare a conversation".to_owned(),
        ))
    }
}
