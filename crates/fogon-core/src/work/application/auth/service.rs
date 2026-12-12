use std::sync::Arc;

use super::error::AuthError;
use super::model::{
    ONLINE_WINDOW_MS, Principal, RegisterRuntime, RuntimeRecord, TokenKind, TokenRecord,
};
use super::ports::{AuthStore, TokenCrypto};
use crate::work::application::{
    Clock, ControlPlane, DomainEvent, EventBus, IdSource, NoopEventBus, WorkError,
};
use crate::work::domain::{HEARTBEAT_MS, LEASE_TTL_MS, WorkspaceName};

/// The longest a claim waits for work (the long-poll's cap).
pub const LONG_POLL_MAX_MS: u64 = 30_000;

/// A token just issued: the only time the secret is shown.
#[derive(Clone, PartialEq, Eq)]
pub struct IssuedToken {
    /// The stored record.
    pub record: TokenRecord,
    /// The secret.
    pub secret: String,
}

impl std::fmt::Debug for IssuedToken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuedToken")
            .field("record", &self.record)
            .field("secret", &"***")
            .finish()
    }
}

/// A runtime that registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// The registry entry.
    pub runtime: RuntimeRecord,
    /// Its own token, shown once.
    pub token: IssuedToken,
    /// How long a lease lasts.
    pub lease_ttl_ms: i64,
    /// How often to send a heartbeat.
    pub heartbeat_ms: i64,
    /// The longest a claim waits.
    pub long_poll_max_ms: u64,
}

/// A runtime as the user routes show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeView {
    /// The registry entry.
    pub runtime: RuntimeRecord,
    /// Whether it was heard from lately.
    pub online: bool,
}

/// What [`AuthService`] stores when it issues a token.
struct NewToken<'a> {
    kind: TokenKind,
    workspace: Option<WorkspaceName>,
    label: &'a str,
    ttl_ms: Option<i64>,
    runtime: Option<String>,
}

/// The token and runtime use cases.
#[derive(Clone)]
pub struct AuthService {
    store: Arc<dyn AuthStore>,
    crypto: Arc<dyn TokenCrypto>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdSource>,
    bus: Arc<dyn EventBus>,
}

impl AuthService {
    /// The use cases over their ports.
    #[must_use]
    pub fn new(
        store: Arc<dyn AuthStore>,
        crypto: Arc<dyn TokenCrypto>,
        clock: Arc<dyn Clock>,
        ids: Arc<dyn IdSource>,
    ) -> Self {
        Self {
            store,
            crypto,
            clock,
            ids,
            bus: Arc::new(NoopEventBus),
        }
    }

    /// The time of the service's clock, Unix milliseconds: what the audit trail stamps.
    #[must_use]
    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    /// Announces `runtime.online` and `runtime.offline` on `bus`.
    #[must_use]
    pub fn with_events(mut self, bus: Arc<dyn EventBus>) -> Self {
        self.bus = bus;
        self
    }

    /// Issues a token of any kind but a runtime's in the `default` workspace (the operator's
    /// has none): what every caller did before workspaces. [`issue_in`](Self::issue_in) takes the
    /// workspace.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] for a runtime kind; [`AuthError::Work`] from the store.
    pub async fn issue(
        &self,
        kind: TokenKind,
        label: &str,
        ttl_ms: Option<i64>,
    ) -> Result<IssuedToken, AuthError> {
        let default = WorkspaceName::default();
        let workspace = (kind != TokenKind::Operator).then_some(&default);
        self.issue_in(kind, workspace, label, ttl_ms).await
    }

    /// Issues a token of any kind but a runtime's (that one comes from
    /// [`register`](Self::register)) in `workspace`: every kind has one but the operator's, which
    /// has none.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] for a runtime kind, a workspace on an operator token or none on any
    /// other; [`AuthError::Work`] with `NotFound` when the workspace does not exist, or from the
    /// store.
    pub async fn issue_in(
        &self,
        kind: TokenKind,
        workspace: Option<&WorkspaceName>,
        label: &str,
        ttl_ms: Option<i64>,
    ) -> Result<IssuedToken, AuthError> {
        if kind == TokenKind::Runtime {
            return Err(AuthError::Invalid(
                "a runtime token comes from registering".to_owned(),
            ));
        }
        match (kind, workspace) {
            (TokenKind::Operator, Some(_)) => {
                return Err(AuthError::Invalid(
                    "an operator token belongs to no workspace".to_owned(),
                ));
            }
            (TokenKind::Operator, None) => {}
            (_, None) => {
                return Err(AuthError::Invalid(
                    "a token of this kind belongs to a workspace".to_owned(),
                ));
            }
            (_, Some(name)) => {
                if !self.store.workspace_exists(name).await? {
                    return Err(WorkError::NotFound {
                        kind: "workspace",
                        id: name.to_string(),
                    }
                    .into());
                }
            }
        }
        let request = NewToken {
            kind,
            workspace: workspace.cloned(),
            label,
            ttl_ms,
            runtime: None,
        };
        self.issue_for(request).await
    }

    async fn issue_for(&self, request: NewToken<'_>) -> Result<IssuedToken, AuthError> {
        let NewToken {
            kind,
            workspace,
            label,
            ttl_ms,
            runtime,
        } = request;
        if label.len() > 64 {
            return Err(AuthError::Invalid(
                "the label is at most 64 bytes".to_owned(),
            ));
        }
        let now = self.clock.now_ms();
        let secret = self.crypto.generate(kind);
        let record = TokenRecord {
            id: self.ids.next_id(),
            kind,
            label: label.to_owned(),
            hash: self.crypto.hash(&secret),
            runtime,
            workspace,
            created_at: now,
            expires_at: ttl_ms.map(|ttl| now.saturating_add(ttl)),
            used_at: None,
            revoked_at: None,
        };
        self.store.insert_token(&record).await?;
        Ok(IssuedToken { record, secret })
    }

    /// Who the secret belongs to.
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] for an unknown, revoked, expired or spent token, and for a
    /// runtime token whose runtime left.
    pub async fn authenticate(&self, secret: &str) -> Result<Principal, AuthError> {
        let record = self
            .store
            .token_by_hash(&self.crypto.hash(secret))
            .await?
            .filter(|record| record.usable(self.clock.now_ms()))
            .ok_or(AuthError::Unauthorized)?;
        // Every kind but the operator's names its workspace; a record that does not is refused.
        match (record.kind, record.workspace.clone()) {
            (TokenKind::Operator, None) => Ok(Principal::Operator {
                token: record.id,
                label: record.label,
            }),
            (TokenKind::Admin, Some(workspace)) => Ok(Principal::Admin {
                token: record.id,
                label: record.label,
                workspace,
            }),
            (TokenKind::User, Some(workspace)) => Ok(Principal::User {
                token: record.id,
                label: record.label,
                workspace,
            }),
            (TokenKind::Registration, Some(workspace)) => Ok(Principal::Registration {
                token: record.id,
                label: record.label,
                workspace,
            }),
            (TokenKind::Runtime, Some(_)) => {
                let id = record.runtime.ok_or(AuthError::Unauthorized)?;
                let runtime = self
                    .store
                    .runtime(&id)
                    .await?
                    .filter(|runtime| runtime.deregistered_at.is_none())
                    .ok_or(AuthError::Unauthorized)?;
                Ok(Principal::Runtime {
                    token: record.id,
                    label: record.label,
                    runtime_id: runtime.id,
                    name: runtime.name,
                    workspace: runtime.workspace,
                })
            }
            _ => Err(AuthError::Unauthorized),
        }
    }

    /// Whether the principal's token (and, for a runtime, its registration) is still good: the
    /// check a long request makes again while it waits.
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] once the token was revoked or expired, or the runtime left.
    pub async fn still_valid(&self, principal: &Principal) -> Result<(), AuthError> {
        let (Principal::Operator { token, .. }
        | Principal::Admin { token, .. }
        | Principal::User { token, .. }
        | Principal::Registration { token, .. }
        | Principal::Runtime { token, .. }) = principal;
        self.store
            .token(token)
            .await?
            .filter(|record| record.usable(self.clock.now_ms()))
            .ok_or(AuthError::Unauthorized)?;
        if let Principal::Runtime { runtime_id, .. } = principal {
            self.store
                .runtime(runtime_id)
                .await?
                .filter(|runtime| runtime.deregistered_at.is_none())
                .ok_or(AuthError::Unauthorized)?;
        }
        Ok(())
    }

    /// Revokes a token by id.
    ///
    /// # Errors
    /// [`AuthError::Work`] with `NotFound` when there is no such token.
    pub async fn revoke(&self, id: &str) -> Result<(), AuthError> {
        if self.store.revoke_token(id, self.clock.now_ms()).await? {
            return Ok(());
        }
        Err(WorkError::NotFound {
            kind: "token",
            id: id.to_owned(),
        }
        .into())
    }

    /// Revokes a token on behalf of `actor`: one in the actor's own workspace, or any at all for
    /// the operator. A token of another workspace answers as if it did not exist.
    ///
    /// # Errors
    /// [`AuthError::Work`] with `NotFound` when there is no such token for the actor.
    pub async fn revoke_as(&self, actor: &Principal, id: &str) -> Result<(), AuthError> {
        self.revoke_within(actor.workspace(), id).await
    }

    /// Revokes a token of `workspace`, whoever asks: one of another workspace answers as if it
    /// did not exist.
    ///
    /// # Errors
    /// [`AuthError::Work`] with `NotFound` when there is no such token in the workspace.
    pub async fn revoke_in(&self, workspace: &WorkspaceName, id: &str) -> Result<(), AuthError> {
        self.revoke_within(Some(workspace), id).await
    }

    async fn revoke_within(
        &self,
        within: Option<&WorkspaceName>,
        id: &str,
    ) -> Result<(), AuthError> {
        let reachable =
            self.store.token(id).await?.is_some_and(|record| {
                within.is_none_or(|own| record.workspace.as_ref() == Some(own))
            });
        if !reachable {
            return Err(WorkError::NotFound {
                kind: "token",
                id: id.to_owned(),
            }
            .into());
        }
        self.revoke(id).await
    }

    /// Trades a registration token for a runtime and its own token. The registration token is
    /// spent only when the request is valid and the name is free.
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] unless `secret` is a usable registration token;
    /// [`AuthError::Invalid`]; [`AuthError::Work`] with `Conflict` when the name is taken.
    pub async fn register(
        &self,
        secret: &str,
        request: &RegisterRuntime,
    ) -> Result<Registered, AuthError> {
        let Principal::Registration {
            token, workspace, ..
        } = self.authenticate(secret).await?
        else {
            return Err(AuthError::Unauthorized);
        };
        request.validate()?;
        let now = self.clock.now_ms();
        let runtime = RuntimeRecord {
            id: self.ids.next_id(),
            name: request.name.clone(),
            labels: request.labels.clone(),
            providers: request.providers.clone(),
            launchers: request.launchers.clone(),
            capacity: request.capacity,
            workspace: workspace.clone(),
            public_key: request.public_key.clone(),
            registered_at: now,
            last_seen_at: now,
            deregistered_at: None,
        };
        // The name and the token are settled together: a taken name never spends the token.
        if !self.store.register_runtime(&token, &runtime, now).await? {
            return Err(AuthError::Unauthorized);
        }
        let token = self
            .issue_for(NewToken {
                kind: TokenKind::Runtime,
                workspace: Some(workspace),
                label: &runtime.name,
                ttl_ms: None,
                runtime: Some(runtime.id.clone()),
            })
            .await?;
        self.bus.publish(DomainEvent::RuntimeOnline {
            runtime: runtime.name.clone(),
            workspace: runtime.workspace.clone(),
        });
        Ok(Registered {
            runtime,
            token,
            lease_ttl_ms: LEASE_TTL_MS,
            heartbeat_ms: HEARTBEAT_MS,
            long_poll_max_ms: LONG_POLL_MAX_MS,
        })
    }

    /// A runtime leaves: its tokens stop working and the runs it holds go back (a claimed run to
    /// the queue, a running one is lost).
    ///
    /// # Errors
    /// [`AuthError::Work`] from the store or the control plane.
    pub async fn deregister(
        &self,
        plane: &ControlPlane,
        runtime_id: &str,
    ) -> Result<(), AuthError> {
        let now = self.clock.now_ms();
        let Some(runtime) = self.store.runtime(runtime_id).await? else {
            return Err(AuthError::Unauthorized);
        };
        self.store.revoke_runtime_tokens(runtime_id, now).await?;
        self.store.deregister_runtime(runtime_id, now).await?;
        plane.release_runtime(&runtime.name).await?;
        self.bus.publish(DomainEvent::RuntimeOffline {
            runtime: runtime.name,
            workspace: runtime.workspace,
        });
        Ok(())
    }

    /// An administrator removes a runtime (by id or by name): its tokens stop working and the
    /// runs it holds are released, as when it deregisters itself.
    ///
    /// # Errors
    /// [`AuthError::Work`] with `NotFound` when no registered runtime has that id or name.
    pub async fn revoke_runtime(
        &self,
        plane: &ControlPlane,
        id_or_name: &str,
    ) -> Result<(), AuthError> {
        self.remove_runtime(None, plane, id_or_name).await
    }

    /// [`revoke_runtime`](Self::revoke_runtime) on behalf of `actor`: a runtime of the actor's own
    /// workspace, or any for the operator. One of another workspace answers as if it did not exist.
    ///
    /// # Errors
    /// [`AuthError::Work`] with `NotFound` when no runtime of the actor has that id or name.
    pub async fn revoke_runtime_as(
        &self,
        actor: &Principal,
        plane: &ControlPlane,
        id_or_name: &str,
    ) -> Result<(), AuthError> {
        self.remove_runtime(actor.workspace(), plane, id_or_name)
            .await
    }

    /// Removes a runtime of `workspace`, by id or name, as [`revoke_runtime_as`](Self::revoke_runtime_as)
    /// does for an actor.
    ///
    /// # Errors
    /// [`AuthError::Work`] with `NotFound` when the workspace has no such runtime.
    pub async fn revoke_runtime_in(
        &self,
        workspace: &WorkspaceName,
        plane: &ControlPlane,
        id_or_name: &str,
    ) -> Result<(), AuthError> {
        self.remove_runtime(Some(workspace), plane, id_or_name)
            .await
    }

    async fn remove_runtime(
        &self,
        within: Option<&WorkspaceName>,
        plane: &ControlPlane,
        id_or_name: &str,
    ) -> Result<(), AuthError> {
        let found = self
            .store
            .runtimes()
            .await?
            .into_iter()
            .filter(|runtime| within.is_none_or(|own| runtime.workspace == *own))
            .find(|runtime| runtime.id == id_or_name || runtime.name == id_or_name)
            .ok_or_else(|| WorkError::NotFound {
                kind: "runtime",
                id: id_or_name.to_owned(),
            })?;
        self.deregister(plane, &found.id).await
    }

    /// Sets the public key of the runtime that is calling (S6): what clients encrypt its secrets
    /// to. Giving another key makes the ciphertexts made for the old one useless.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] for a text that is not a key; [`AuthError::Unauthorized`] when the
    /// runtime is not registered.
    pub async fn set_runtime_key(
        &self,
        runtime_id: &str,
        public_key: &str,
    ) -> Result<(), AuthError> {
        super::model::check_public_key(public_key)?;
        if self.store.set_runtime_key(runtime_id, public_key).await? {
            Ok(())
        } else {
            Err(AuthError::Unauthorized)
        }
    }

    /// The registry entry of a runtime that is calling, by id; notes that it was heard from.
    ///
    /// # Errors
    /// [`AuthError::Work`] from the store.
    pub async fn seen(&self, runtime_id: &str) -> Result<RuntimeRecord, AuthError> {
        let now = self.clock.now_ms();
        self.store.touch_runtime(runtime_id, now).await?;
        self.store
            .runtime(runtime_id)
            .await?
            .filter(|runtime| runtime.deregistered_at.is_none())
            .ok_or(AuthError::Unauthorized)
    }

    /// The registry, with who is online.
    ///
    /// # Errors
    /// [`AuthError::Work`] from the store.
    pub async fn runtimes(&self) -> Result<Vec<RuntimeView>, AuthError> {
        self.runtimes_of(None).await
    }

    /// The runtimes of one workspace.
    ///
    /// # Errors
    /// [`AuthError::Work`] from the store.
    pub async fn runtimes_in(
        &self,
        workspace: &WorkspaceName,
    ) -> Result<Vec<RuntimeView>, AuthError> {
        self.runtimes_of(Some(workspace)).await
    }

    async fn runtimes_of(
        &self,
        workspace: Option<&WorkspaceName>,
    ) -> Result<Vec<RuntimeView>, AuthError> {
        let now = self.clock.now_ms();
        Ok(self
            .store
            .runtimes()
            .await?
            .into_iter()
            .filter(|runtime| workspace.is_none_or(|own| runtime.workspace == *own))
            .map(|runtime| RuntimeView {
                online: now - runtime.last_seen_at <= ONLINE_WINDOW_MS,
                runtime,
            })
            .collect())
    }
}
