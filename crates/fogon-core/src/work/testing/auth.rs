use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;

use super::doubles::{FixedClock, Harness, SequentialIds};
use crate::work::application::{
    AuthService, AuthStore, RuntimeRecord, TokenCrypto, TokenKind, TokenRecord, WorkError,
};
use crate::work::domain::WorkspaceName;

/// A [`TokenCrypto`] for tests: counting secrets, and a hash that is the secret reversed so a test
/// can tell a stored hash from a secret.
#[derive(Debug, Default)]
pub struct PlainCrypto(AtomicU64);

impl TokenCrypto for PlainCrypto {
    fn generate(&self, kind: TokenKind) -> String {
        format!(
            "{}-secret-{}",
            kind.as_str(),
            self.0.fetch_add(1, Ordering::SeqCst) + 1
        )
    }

    fn hash(&self, secret: &str) -> String {
        format!("hash:{}", secret.chars().rev().collect::<String>())
    }
}

#[derive(Debug, Default)]
struct State {
    /// The workspaces besides `default`, which always exists.
    workspaces: BTreeSet<WorkspaceName>,
    tokens: BTreeMap<String, TokenRecord>,
    runtimes: BTreeMap<String, RuntimeRecord>,
}

/// An [`AuthStore`] in memory, for tests and the conformance suite.
#[derive(Debug, Default)]
pub struct InMemoryAuthStore(Mutex<State>);

impl InMemoryAuthStore {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Makes a workspace exist for [`AuthStore::workspace_exists`] (the `default` one always does).
    pub fn add_workspace(&self, name: &WorkspaceName) {
        self.lock().workspaces.insert(name.clone());
    }

    /// Every token as stored (tests look at what is kept).
    #[must_use]
    pub fn tokens(&self) -> Vec<TokenRecord> {
        self.lock().tokens.values().cloned().collect()
    }
}

#[async_trait]
impl AuthStore for InMemoryAuthStore {
    async fn workspace_exists(&self, name: &WorkspaceName) -> Result<bool, WorkError> {
        Ok(*name == WorkspaceName::default() || self.lock().workspaces.contains(name))
    }

    async fn insert_token(&self, token: &TokenRecord) -> Result<(), WorkError> {
        let mut state = self.lock();
        let clash = state
            .tokens
            .values()
            .any(|known| known.id == token.id || known.hash == token.hash);
        if clash {
            return Err(WorkError::Conflict("the token exists".to_owned()));
        }
        state.tokens.insert(token.id.clone(), token.clone());
        Ok(())
    }

    async fn token_by_hash(&self, hash: &str) -> Result<Option<TokenRecord>, WorkError> {
        Ok(self
            .lock()
            .tokens
            .values()
            .find(|t| t.hash == hash)
            .cloned())
    }

    async fn token(&self, id: &str) -> Result<Option<TokenRecord>, WorkError> {
        Ok(self.lock().tokens.get(id).cloned())
    }

    async fn consume_registration(&self, id: &str, now: i64) -> Result<bool, WorkError> {
        let mut state = self.lock();
        match state.tokens.get_mut(id) {
            Some(token) if token.kind == TokenKind::Registration && token.usable(now) => {
                token.used_at = Some(now);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn register_runtime(
        &self,
        token_id: &str,
        runtime: &RuntimeRecord,
        now: i64,
    ) -> Result<bool, WorkError> {
        let mut state = self.lock();
        let name_taken = state
            .runtimes
            .values()
            .any(|known| known.name == runtime.name && known.deregistered_at.is_none());
        if name_taken {
            return Err(WorkError::Conflict("the runtime name is taken".to_owned()));
        }
        match state.tokens.get_mut(token_id) {
            Some(token) if token.kind == TokenKind::Registration && token.usable(now) => {
                token.used_at = Some(now);
            }
            _ => return Ok(false),
        }
        state.runtimes.insert(runtime.id.clone(), runtime.clone());
        Ok(true)
    }

    async fn revoke_token(&self, id: &str, now: i64) -> Result<bool, WorkError> {
        let mut state = self.lock();
        match state.tokens.get_mut(id) {
            Some(token) if token.revoked_at.is_none() => {
                token.revoked_at = Some(now);
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn revoke_runtime_tokens(&self, runtime_id: &str, now: i64) -> Result<(), WorkError> {
        for token in self.lock().tokens.values_mut() {
            if token.runtime.as_deref() == Some(runtime_id) && token.revoked_at.is_none() {
                token.revoked_at = Some(now);
            }
        }
        Ok(())
    }

    async fn insert_runtime(&self, runtime: &RuntimeRecord) -> Result<(), WorkError> {
        let mut state = self.lock();
        let taken = state
            .runtimes
            .values()
            .any(|known| known.name == runtime.name && known.deregistered_at.is_none());
        if taken {
            return Err(WorkError::Conflict("the runtime name is taken".to_owned()));
        }
        state.runtimes.insert(runtime.id.clone(), runtime.clone());
        Ok(())
    }

    async fn runtime(&self, id: &str) -> Result<Option<RuntimeRecord>, WorkError> {
        Ok(self.lock().runtimes.get(id).cloned())
    }

    async fn runtimes(&self) -> Result<Vec<RuntimeRecord>, WorkError> {
        let mut found: Vec<RuntimeRecord> = self
            .lock()
            .runtimes
            .values()
            .filter(|r| r.deregistered_at.is_none())
            .cloned()
            .collect();
        found.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(found)
    }

    async fn set_runtime_key(&self, id: &str, public_key: &str) -> Result<bool, WorkError> {
        match self.lock().runtimes.get_mut(id) {
            Some(runtime) if runtime.deregistered_at.is_none() => {
                runtime.public_key = Some(public_key.to_owned());
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn touch_runtime(&self, id: &str, now: i64) -> Result<(), WorkError> {
        if let Some(runtime) = self.lock().runtimes.get_mut(id) {
            runtime.last_seen_at = now;
        }
        Ok(())
    }

    async fn deregister_runtime(&self, id: &str, now: i64) -> Result<bool, WorkError> {
        match self.lock().runtimes.get_mut(id) {
            Some(runtime) if runtime.deregistered_at.is_none() => {
                runtime.deregistered_at = Some(now);
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

/// The control plane harness plus an [`AuthService`] over the in-memory stores, on the same
/// clock.
pub struct AuthHarness {
    /// The work side.
    pub work: Harness,
    /// The auth use cases.
    pub auth: AuthService,
    /// Their store.
    pub store: Arc<InMemoryAuthStore>,
    /// The clock both share.
    pub clock: Arc<FixedClock>,
}

impl AuthHarness {
    /// A fresh harness.
    #[must_use]
    pub fn new() -> Self {
        let work = Harness::new();
        let store = Arc::new(InMemoryAuthStore::default());
        let clock = work.clock.clone();
        let auth = AuthService::new(
            store.clone(),
            Arc::new(PlainCrypto::default()),
            clock.clone(),
            Arc::new(SequentialIds::default()),
        );
        Self {
            work,
            auth,
            store,
            clock,
        }
    }
}

impl Default for AuthHarness {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_in_memory_auth_store_passes_the_conformance_suite() {
        crate::work::testing::block_on(crate::work::testing::auth_conformance::run_all(|| async {
            InMemoryAuthStore::default()
        }));
    }
}
