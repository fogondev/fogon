//! The secrets of agents and projects (S6, D143). They are end-to-end encrypted: the user's client
//! encrypts each value to the public keys of the runtimes it picks, the orchestrator keeps the
//! ciphertext of each runtime and nothing else, and a runtime decrypts at run time. This module
//! has no crypto: it stores, lists and hands out ciphertext.

use std::collections::BTreeMap;
use std::sync::Arc;

use async_trait::async_trait;

use super::auth::AuthStore;
use super::error::WorkError;
use super::ports::{Clock, WorkStore};
use crate::work::domain::{
    AgentName, DomainError, RunSecret, SecretName, SecretScope, SecretSummary, WorkspaceName,
    check_ciphertexts,
};

/// Where the ciphertexts live: one per (workspace, scope, name) and runtime. SQL, if any, never
/// leaves the adapter. A list never carries a ciphertext; only [`secrets_for`](Self::secrets_for)
/// does, and only the asking runtime's own.
#[async_trait]
pub trait SecretStore: Send + Sync {
    /// Writes a secret: the ciphertexts replace the ones it had (a runtime not in the map no
    /// longer holds it). The first write sets `created_at`; later ones keep it.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    #[allow(clippy::too_many_arguments)] // workspace, scope, name, ciphertexts and clock: one each
    async fn put_secret(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
        ciphertexts: &BTreeMap<String, String>,
        now: i64,
    ) -> Result<SecretSummary, WorkError>;

    /// The secrets of a workspace, sorted by scope and name, with no ciphertext.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn secrets(&self, workspace: &WorkspaceName) -> Result<Vec<SecretSummary>, WorkError>;

    /// Deletes a secret; `false` when there was none.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn delete_secret(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
    ) -> Result<bool, WorkError>;

    /// Deletes every secret of a scope (its agent was deleted).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn delete_scope(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
    ) -> Result<(), WorkError>;

    /// The secrets of these scopes as `runtime` gets them: every one that exists, with the
    /// runtime's own ciphertext or none. Sorted by scope and name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn secrets_for(
        &self,
        workspace: &WorkspaceName,
        scopes: &[SecretScope],
        runtime: &str,
    ) -> Result<Vec<RunSecret>, WorkError>;
}

/// The secret use cases over their ports.
#[derive(Clone)]
pub struct SecretService {
    store: Arc<dyn SecretStore>,
    work: Arc<dyn WorkStore>,
    auth: Arc<dyn AuthStore>,
    clock: Arc<dyn Clock>,
}

impl SecretService {
    /// The use cases over their ports.
    #[must_use]
    pub fn new(
        store: Arc<dyn SecretStore>,
        work: Arc<dyn WorkStore>,
        auth: Arc<dyn AuthStore>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            store,
            work,
            auth,
            clock,
        }
    }

    /// Stores the ciphertexts of a secret of a scope of `workspace`, replacing the ones it had.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the agent or project is not in the workspace;
    /// [`WorkError::Domain`] (invalid) when a ciphertext is not an armored `age` one, or names a
    /// runtime the workspace does not have.
    pub async fn put(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
        ciphertexts: &BTreeMap<String, String>,
    ) -> Result<SecretSummary, WorkError> {
        check_ciphertexts(ciphertexts)?;
        self.require_scope(workspace, scope).await?;
        let registered: Vec<String> = self
            .auth
            .runtimes()
            .await?
            .into_iter()
            .filter(|runtime| runtime.workspace == *workspace)
            .map(|runtime| runtime.name)
            .collect();
        if let Some(unknown) = ciphertexts.keys().find(|name| !registered.contains(name)) {
            return Err(DomainError::Invalid(format!(
                "the workspace {workspace} has no runtime named {unknown}"
            ))
            .into());
        }
        self.store
            .put_secret(workspace, scope, name, ciphertexts, self.clock.now_ms())
            .await
    }

    /// The secrets of a workspace: names, scopes and which runtimes hold them.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn list(&self, workspace: &WorkspaceName) -> Result<Vec<SecretSummary>, WorkError> {
        self.store.secrets(workspace).await
    }

    /// Deletes a secret.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such secret.
    pub async fn delete(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
        name: &SecretName,
    ) -> Result<(), WorkError> {
        if self.store.delete_secret(workspace, scope, name).await? {
            Ok(())
        } else {
            Err(WorkError::NotFound {
                kind: "secret",
                id: format!("{scope}/{name}"),
            })
        }
    }

    /// Forgets every secret of a scope: its agent was deleted, and a new one of the same name must
    /// not inherit them.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn forget_scope(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
    ) -> Result<(), WorkError> {
        self.store.delete_scope(workspace, scope).await
    }

    /// The secrets a run of `agent` in `project` needs, as the runtime `runtime` gets them. When
    /// the agent and the project both have a secret of one name, the project's wins.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn for_run(
        &self,
        workspace: &WorkspaceName,
        runtime: &str,
        agent: Option<&AgentName>,
        project: &str,
    ) -> Result<Vec<RunSecret>, WorkError> {
        let mut scopes = vec![SecretScope::Project(project.to_owned())];
        if let Some(agent) = agent {
            scopes.push(SecretScope::Agent(agent.clone()));
        }
        let mut found = self.store.secrets_for(workspace, &scopes, runtime).await?;
        // The store lists both scopes; a name the project has is the project's alone.
        let project_names: Vec<SecretName> = found
            .iter()
            .filter(|secret| matches!(secret.scope, SecretScope::Project(_)))
            .map(|secret| secret.name.clone())
            .collect();
        found.retain(|secret| {
            matches!(secret.scope, SecretScope::Project(_)) || !project_names.contains(&secret.name)
        });
        Ok(found)
    }

    async fn require_scope(
        &self,
        workspace: &WorkspaceName,
        scope: &SecretScope,
    ) -> Result<(), WorkError> {
        let (kind, id, present) = match scope {
            SecretScope::Agent(name) => (
                "agent",
                name.to_string(),
                self.work.agent(workspace, name).await?.is_some(),
            ),
            SecretScope::Project(name) => (
                "project",
                name.clone(),
                self.work
                    .project(name)
                    .await?
                    .is_some_and(|project| project.workspace == *workspace),
            ),
        };
        if present {
            Ok(())
        } else {
            Err(WorkError::NotFound { kind, id })
        }
    }
}
