//! [`Host`] for a Fogón agent run.

use async_trait::async_trait;
use brasa_core::domain::TaskId;
use brasa_mcp::{Host, HostError, Identity};
use fogon_core::workflow::domain::IssueThread;

use crate::run::Runs;

/// The host of one agent: its identity is fixed when the server starts; the task and the taint
/// are read from the current run on every call.
pub struct FogonHost {
    identity: Identity,
    runs: Runs,
}

impl FogonHost {
    /// The host of the agent `identity`, reading its runs with `runs`.
    #[must_use]
    pub fn new(identity: Identity, runs: Runs) -> Self {
        Self { identity, runs }
    }

    async fn thread(&self) -> Result<IssueThread, String> {
        let (issue, threads) = self.runs.issue().await?;
        threads
            .thread(&issue.id)
            .await
            .map_err(|e| format!("the run's issue cannot be read: {e}"))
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
/// that is neither a member nor an agent, or comments the orchestrator left out.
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
        Ok(self.thread().await.as_ref().map_or(true, is_tainted))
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
