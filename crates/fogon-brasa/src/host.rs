//! [`Host`] for a Fogón agent run.

use std::collections::{BTreeSet, HashMap};

use async_trait::async_trait;
use brasa_core::domain::{IdError, TaskId};
use brasa_mcp::{Host, HostError, Identity};
use fogon_core::factory::domain::RemoteId;
use fogon_core::workflow::application::IssueThreads;
use fogon_core::workflow::domain::{AuthorKind, IssueThread};

use crate::run::Runs;

/// The one Brasa profile every agent of a project shares (harness v2, S2). Memory is the
/// project's: the space names it, and no role or agent splits it, so the profile is the same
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
    /// Roles that can read text from outside the workspace (D67): their agents' attachments
    /// taint the run.
    outside: BTreeSet<String>,
    /// The role of the agent, only to tell whether it is one of `outside`: it is not a memory key.
    role: String,
}

impl FogonHost {
    /// The host of the agent `identity`, reading its runs with `runs`.
    #[must_use]
    pub fn new(identity: Identity, runs: Runs) -> Self {
        Self {
            identity,
            runs,
            outside: BTreeSet::new(),
            role: String::new(),
        }
    }

    /// The roles whose agents can read text from outside the workspace, today those with
    /// `network: true` (D67). A comment or an attachment by one of their agents taints the run,
    /// and so does a run of one of these roles.
    #[must_use]
    pub fn reading_outside(mut self, own_role: &str, roles: BTreeSet<String>) -> Self {
        own_role.clone_into(&mut self.role);
        self.outside = roles;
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
        // CISO E3: a run whose own role reads outside text may have read it itself.
        if self.outside.contains(&self.role) {
            return Ok(true);
        }
        let (issue, threads) = self.runs.issue().await?;
        let thread = threads
            .thread(&issue.id)
            .await
            .map_err(|e| format!("the run's issue cannot be read: {e}"))?;
        if is_tainted(&thread) {
            return Ok(true);
        }
        self.outside_attachment(&thread, threads.as_ref()).await
    }

    /// Whether an agent of a role that reads outside text wrote to the thread, in a comment or
    /// an attachment (D67, CISO E2). An agent whose role cannot be told fails closed.
    async fn outside_attachment(
        &self,
        thread: &IssueThread,
        threads: &dyn IssueThreads,
    ) -> Result<bool, String> {
        let mut roles: HashMap<&RemoteId, Option<String>> = HashMap::new();
        for comment in &thread.comments {
            // With no outside-reading role, only attachments need the author's role: an
            // unknown role still fails closed for them.
            let relevant = comment.attachments > 0 || !self.outside.is_empty();
            if comment.author.kind != AuthorKind::Agent || !relevant {
                continue;
            }
            let author = &comment.author.id;
            if !roles.contains_key(author) {
                let role = threads
                    .agent_role(author)
                    .await
                    .map_err(|e| format!("the role of an agent cannot be read: {e}"))?;
                roles.insert(author, role);
            }
            match &roles[author] {
                Some(role) if !self.outside.contains(role) => {}
                _ => return Ok(true),
            }
        }
        Ok(false)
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
/// that is neither a member nor an agent, or comments the orchestrator left out. Agents'
/// attachments are checked by [`FogonHost`], which knows their roles (D67).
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
