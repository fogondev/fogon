use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;

use crate::work::application::{AuditEntry, AuditLog, AuditQuery, WorkError};

/// An [`AuditLog`] in memory, for tests and the conformance suite.
#[derive(Debug, Default)]
pub struct InMemoryAuditLog(Mutex<Vec<AuditEntry>>);

impl InMemoryAuditLog {
    fn lock(&self) -> MutexGuard<'_, Vec<AuditEntry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Every entry, oldest first (tests look at what is kept).
    #[must_use]
    pub fn entries(&self) -> Vec<AuditEntry> {
        self.lock().clone()
    }
}

#[async_trait]
impl AuditLog for InMemoryAuditLog {
    async fn append(&self, entry: &AuditEntry) -> Result<(), WorkError> {
        let mut log = self.lock();
        let mut stored = entry.clone();
        stored.id = log.last().map_or(0, |last| last.id) + 1;
        log.push(stored);
        Ok(())
    }

    async fn list(&self, query: &AuditQuery) -> Result<Vec<AuditEntry>, WorkError> {
        Ok(self
            .lock()
            .iter()
            .rev()
            .filter(|entry| query.before.is_none_or(|before| entry.id < before))
            .filter(|entry| match &entry.workspace {
                Some(workspace) => *workspace == query.workspace,
                None => query.with_operator_level,
            })
            .take(query.limit as usize)
            .cloned()
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_in_memory_audit_log_passes_the_conformance_suite() {
        crate::work::testing::block_on(crate::work::testing::audit_conformance::run_all(
            || async { InMemoryAuditLog::default() },
        ));
    }
}
