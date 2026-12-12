use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;

use crate::work::application::{SecretStore, WorkError};
use crate::work::domain::{RunSecret, SecretName, SecretScope, SecretSummary, WorkspaceName};

#[derive(Debug, Clone)]
struct Stored {
    ciphertexts: BTreeMap<String, String>,
    created_at: i64,
    updated_at: i64,
}

type Key = (WorkspaceName, SecretScope, SecretName);

/// A [`SecretStore`] in memory, for tests and the conformance suite.
#[derive(Debug, Default)]
pub struct InMemorySecretStore(Mutex<BTreeMap<Key, Stored>>);

impl InMemorySecretStore {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<Key, Stored>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Everything the store holds, as text: what a test greps for a plaintext.
    #[must_use]
    pub fn dump(&self) -> String {
        format!("{:?}", self.lock())
    }
}

fn summary(key: &Key, stored: &Stored) -> SecretSummary {
    SecretSummary {
        scope: key.1.clone(),
        name: key.2.clone(),
        runtimes: stored.ciphertexts.keys().cloned().collect(),
        created_at: stored.created_at,
        updated_at: stored.updated_at,
    }
}

#[async_trait]
impl SecretStore for InMemorySecretStore {
    async fn put_secret(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
        ciphertexts: &BTreeMap<String, String>,
        now: i64,
    ) -> Result<SecretSummary, WorkError> {
        let key = (workspace.clone(), scope.clone(), name.clone());
        let mut all = self.lock();
        let created_at = all.get(&key).map_or(now, |known| known.created_at);
        let stored = Stored {
            ciphertexts: ciphertexts.clone(),
            created_at,
            updated_at: now,
        };
        let made = summary(&key, &stored);
        all.insert(key, stored);
        Ok(made)
    }

    async fn secrets(&self, workspace: &WorkspaceName) -> Result<Vec<SecretSummary>, WorkError> {
        Ok(self
            .lock()
            .iter()
            .filter(|(key, _)| key.0 == *workspace)
            .map(|(key, stored)| summary(key, stored))
            .collect())
    }

    async fn delete_secret(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
    ) -> Result<bool, WorkError> {
        let key = (workspace.clone(), scope.clone(), name.clone());
        Ok(self.lock().remove(&key).is_some())
    }

    async fn delete_scope(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
    ) -> Result<(), WorkError> {
        self.lock()
            .retain(|key, _| !(key.0 == *workspace && key.1 == *scope));
        Ok(())
    }

    async fn secrets_for(
        &self,
        workspace: &WorkspaceName,
        scopes: &[SecretScope],
        runtime: &str,
    ) -> Result<Vec<RunSecret>, WorkError> {
        Ok(self
            .lock()
            .iter()
            .filter(|(key, _)| key.0 == *workspace && scopes.contains(&key.1))
            .map(|(key, stored)| RunSecret {
                scope: key.1.clone(),
                name: key.2.clone(),
                ciphertext: stored.ciphertexts.get(runtime).cloned(),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_in_memory_secret_store_passes_the_conformance_suite() {
        crate::work::testing::block_on(crate::work::testing::secrets_conformance::run_all(
            || async { InMemorySecretStore::default() },
        ));
    }
}
