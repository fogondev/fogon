use super::{MemoryError, MemoryPort};
use crate::memory::domain::{Proposal, ProposalDraft, ProposalStamp, ProposalSummary, RoleId};

/// Validate what an agent proposed and record it as pending for the server's `role`.
///
/// The `stamp` (id and time) comes from the caller (the core has no clock or randomness); the
/// role and agent are the server's, never the draft's.
///
/// # Errors
/// [`MemoryError::Invalid`] naming the field when a rule is broken, or what the port returns.
pub async fn propose_memory(
    port: &dyn MemoryPort,
    role: &RoleId,
    agent: &str,
    stamp: ProposalStamp,
    draft: ProposalDraft,
) -> Result<ProposalSummary, MemoryError> {
    let proposal = draft
        .into_proposal(role, agent, stamp)
        .map_err(|e| MemoryError::Invalid(e.to_string()))?;
    port.propose(proposal).await
}

/// The pending proposals of `role`, oldest first.
///
/// # Errors
/// What the port returns.
pub async fn pending_proposals(
    port: &dyn MemoryPort,
    role: &RoleId,
) -> Result<Vec<ProposalSummary>, MemoryError> {
    let proposals = port.proposals(Some(role)).await?;
    Ok(proposals.iter().map(Proposal::summary).collect())
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::memory::application::{Decided, Inbox, Preview, Recall};
    use crate::memory::domain::{ChangeKind, MemoryRef, ProposalId, Reason, RecallQuery};

    #[derive(Default)]
    struct Fake(Mutex<Vec<Proposal>>);

    #[async_trait]
    impl MemoryPort for Fake {
        async fn recall(&self, _: &RoleId, _: &RecallQuery) -> Result<Recall, MemoryError> {
            Ok(Recall::default())
        }

        async fn propose(&self, proposal: Proposal) -> Result<ProposalSummary, MemoryError> {
            let summary = proposal.summary();
            self.0.lock().unwrap().push(proposal);
            Ok(summary)
        }

        async fn proposals(&self, role: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError> {
            let all = self.0.lock().unwrap().clone();
            Ok(all
                .into_iter()
                .filter(|p| role.is_none_or(|r| p.role == *r))
                .collect())
        }

        async fn inbox(&self, _: Option<&RoleId>) -> Result<Inbox, MemoryError> {
            Err(MemoryError::Backend("not used".into()))
        }

        async fn preview(&self, _: &ProposalId) -> Result<Preview, MemoryError> {
            Err(MemoryError::Backend("not used".into()))
        }

        async fn approve(&self, _: &ProposalId) -> Result<Decided, MemoryError> {
            Err(MemoryError::Backend("not used".into()))
        }

        async fn reject(&self, _: &ProposalId, _: &Reason) -> Result<Decided, MemoryError> {
            Err(MemoryError::Backend("not used".into()))
        }

        async fn forget(&self, _: &MemoryRef, _: &Reason) -> Result<Decided, MemoryError> {
            Err(MemoryError::Backend("not used".into()))
        }
    }

    fn draft() -> ProposalDraft {
        ProposalDraft {
            kind: ChangeKind::Add,
            title: Some("Resolve the tree first".into()),
            body: Some("Run cargo tree.".into()),
            target: None,
            reason: "It saved a day.".into(),
            task: "fogon/FOGO-58".into(),
        }
    }

    fn stamp() -> ProposalStamp {
        ProposalStamp {
            id: "0193a8c4-1111-7222-8333-444455556666"
                .parse::<ProposalId>()
                .unwrap(),
            created_at: "2026-12-06T12:00:00Z".into(),
        }
    }

    #[tokio::test]
    async fn records_the_proposal_for_the_servers_role_and_agent() {
        let fake = Fake::default();
        let role: RoleId = "architect".parse().unwrap();
        let summary = propose_memory(&fake, &role, "Arch", stamp(), draft())
            .await
            .unwrap();
        assert_eq!(summary.agent, "Arch");
        let stored = fake.0.lock().unwrap();
        assert_eq!(stored[0].role, role);
    }

    #[tokio::test]
    async fn refuses_a_broken_rule_without_calling_the_port() {
        let fake = Fake::default();
        let role: RoleId = "architect".parse().unwrap();
        let mut bad = draft();
        bad.body = Some("hidden\u{200B}".into());
        let err = propose_memory(&fake, &role, "Arch", stamp(), bad)
            .await
            .unwrap_err();
        assert!(matches!(&err, MemoryError::Invalid(m) if m.contains("U+200B")));
        assert!(fake.0.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn lists_only_the_roles_proposals() {
        let fake = Fake::default();
        let architect: RoleId = "architect".parse().unwrap();
        let developer: RoleId = "developer".parse().unwrap();
        propose_memory(&fake, &architect, "A", stamp(), draft())
            .await
            .unwrap();
        assert_eq!(pending_proposals(&fake, &architect).await.unwrap().len(), 1);
        assert_eq!(pending_proposals(&fake, &developer).await.unwrap().len(), 0);
    }
}
