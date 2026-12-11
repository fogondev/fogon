//! [`Host`] for a Fogón agent run.

use async_trait::async_trait;
use brasa_core::domain::{IdError, TaskId};
use brasa_mcp::{Host, HostError, Identity};
use fogon_core::issue_thread::domain::IssueThread;

use crate::run::Runs;

/// The one Brasa profile every agent of a project shares (harness v2, S2). Memory is the
/// project's: the space names it, and no agent splits it, so the profile is the same
/// fixed name for everyone.
pub const PROJECT_PROFILE: &str = fogon_core::factory::application::MEMORY_PROFILE;

/// The identity of `agent` working on `project`: space `<project>`, the shared
/// [`PROJECT_PROFILE`]. Every session of a project gets the same space and profile, so they read
/// and write the same memory.
///
/// # Errors
/// When `project` or `agent` is not a valid Brasa identity.
pub fn project_identity(project: &str, agent: &str) -> Result<Identity, IdError> {
    Identity::new(project, PROJECT_PROFILE, agent)
}

/// The host of one agent: its identity is fixed when the server starts; the task and the taint
/// are read from the current run on every call.
pub struct FogonHost {
    identity: Identity,
    pub(crate) runs: Runs,
    /// Whether the agent's policy lets it read text from outside the workspace (D67: `network`).
    /// What it wrote, and its own runs, may carry that text.
    network: bool,
}

impl FogonHost {
    /// The host of the agent `identity`, reading its runs with `runs`.
    #[must_use]
    pub fn new(identity: Identity, runs: Runs) -> Self {
        Self {
            identity,
            runs,
            network: false,
        }
    }

    /// Whether the project's agent can read text from outside the workspace: its policy has
    /// `network: true` (D67). The taint is decided per project agent: a run of that agent may have
    /// read outside text itself, and so may anything the agent wrote to the thread.
    #[must_use]
    pub fn reading_outside(mut self, network: bool) -> Self {
        self.network = network;
        self
    }

    /// The task of the current run: its issue, read with the run's own credential; `None` when
    /// the run works on no issue (a chat turn).
    ///
    /// # Errors
    /// When there is no run or its issue cannot be read.
    pub async fn current_task(&self) -> Result<Option<TaskId>, String> {
        match self.runs.current_if_any().await? {
            Some((_, issue, _)) => TaskId::new(issue.key).map(Some).map_err(|e| e.to_string()),
            None => Ok(None),
        }
    }

    async fn is_tainted(&self) -> Result<bool, String> {
        // security review E3: a run of an agent that reads outside text may have read it itself.
        if self.network {
            return Ok(true);
        }
        let (issue, threads) = self.runs.issue().await?;
        let thread = threads
            .thread(&issue.id)
            .await
            .map_err(|e| format!("the run's issue cannot be read: {e}"))?;
        Ok(is_tainted(&thread))
    }
}

/// Whether `claimed` names the issue `key`: the key itself, or `<project>/<key>`.
pub(crate) fn names(claimed: &str, key: &str) -> bool {
    claimed == key
        || claimed
            .rsplit_once('/')
            .is_some_and(|(project, rest)| !project.is_empty() && rest == key)
}

/// Whether text from outside the workspace reached the issue: a creator or a comment author
/// that is neither a member nor an agent, or comments the orchestrator left out. Whether the agent itself
/// read outside text is [`FogonHost::reading_outside`] (D67).
#[must_use]
pub fn is_tainted(thread: &IssueThread) -> bool {
    thread.truncated
        || !thread.creator.kind.is_trusted()
        || thread.comments.iter().any(|c| !c.author.kind.is_trusted())
}

#[async_trait]
impl Host for FogonHost {
    fn identity(&self) -> &Identity {
        &self.identity
    }

    async fn task(&self, claimed: &str) -> Result<TaskId, HostError> {
        let (issue, _) = self.runs.issue().await.map_err(HostError)?;
        if !names(claimed.trim(), &issue.key) {
            return Err(HostError(format!(
                "this run works on {}, not on {claimed}",
                issue.key
            )));
        }
        TaskId::new(issue.key).map_err(|e| HostError(e.to_string()))
    }

    /// Fails closed: when the thread cannot be read, the run counts as tainted.
    async fn tainted(&self) -> Result<bool, HostError> {
        Ok(self.is_tainted().await.unwrap_or(true))
    }
}

#[cfg(test)]
mod tests {
    use super::names;

    #[test]
    fn a_claim_names_the_issue_with_or_without_a_project() {
        assert!(names("FOGO-116", "FOGO-116"));
        assert!(names("fogon/FOGO-116", "FOGO-116"));
        for other in [
            "FOGO-11",
            "FOGO-1166",
            "/FOGO-116",
            "fogon/FOGO-117",
            "fogo-116",
            "",
        ] {
            assert!(!names(other, "FOGO-116"), "{other:?}");
        }
    }
}
