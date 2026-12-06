use super::{MemoryError, MemoryPort, Recall};
use crate::memory::domain::{MemoryScope, RecallQuery, RoleId};

/// Validate the raw input of a recall and run it for `role`.
///
/// # Errors
/// [`MemoryError::Invalid`] naming the field when the input breaks a limit, or what the
/// port returns.
pub async fn recall_memory(
    port: &dyn MemoryPort,
    role: &RoleId,
    query: Option<String>,
    scopes: Option<Vec<MemoryScope>>,
    limit: Option<u32>,
) -> Result<Recall, MemoryError> {
    let query =
        RecallQuery::new(query, scopes, limit).map_err(|e| MemoryError::Invalid(e.to_string()))?;
    port.recall(role, &query).await
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::memory::application::{Decided, Inbox, Preview};
    use crate::memory::domain::{MemoryRef, Proposal, ProposalId, ProposalSummary, Reason};

    #[derive(Default)]
    struct Fake(Mutex<Vec<(RoleId, RecallQuery)>>);

    #[async_trait]
    impl MemoryPort for Fake {
        async fn recall(&self, role: &RoleId, query: &RecallQuery) -> Result<Recall, MemoryError> {
            self.0.lock().unwrap().push((role.clone(), query.clone()));
            Ok(Recall::default())
        }

        async fn propose(&self, _: Proposal) -> Result<ProposalSummary, MemoryError> {
            Err(MemoryError::Backend("not used".into()))
        }

        async fn proposals(&self, _: Option<&RoleId>) -> Result<Vec<Proposal>, MemoryError> {
            Ok(Vec::new())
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

    #[tokio::test]
    async fn passes_a_valid_query_to_the_port_for_the_servers_role() {
        let fake = Fake::default();
        let role: RoleId = "architect".parse().unwrap();
        recall_memory(&fake, &role, Some("a b".into()), None, Some(5))
            .await
            .unwrap();
        let calls = fake.0.lock().unwrap();
        assert_eq!(calls[0].0, role);
        assert_eq!(calls[0].1.query(), Some("a b"));
        assert_eq!(calls[0].1.limit(), 5);
    }

    #[tokio::test]
    async fn refuses_invalid_input_without_calling_the_port() {
        let fake = Fake::default();
        let role: RoleId = "architect".parse().unwrap();
        let err = recall_memory(&fake, &role, None, None, Some(99))
            .await
            .unwrap_err();
        assert!(matches!(&err, MemoryError::Invalid(m) if m.contains("limit")));
        assert!(fake.0.lock().unwrap().is_empty());
    }
}
