use std::sync::Arc;

use super::error::AuthError;
use super::model::{
    ONLINE_WINDOW_MS, Principal, RegisterRuntime, RuntimeRecord, TokenKind, TokenRecord,
};
use super::ports::{AuthStore, TokenCrypto};
use crate::work::application::{
    Clock, ControlPlane, DomainEvent, EventBus, IdSource, NoopEventBus, WorkError,
};
use crate::work::domain::{HEARTBEAT_MS, LEASE_TTL_MS};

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

    /// Announces `runtime.online` and `runtime.offline` on `bus`.
    #[must_use]
    pub fn with_events(mut self, bus: Arc<dyn EventBus>) -> Self {
        self.bus = bus;
        self
    }

    /// Issues a token of any kind but a runtime's (that one comes from [`register`](Self::register)).
    ///
    /// # Errors
    /// [`AuthError::Invalid`] for a runtime kind; [`AuthError::Work`] from the store.
    pub async fn issue(
        &self,
        kind: TokenKind,
        label: &str,
        ttl_ms: Option<i64>,
    ) -> Result<IssuedToken, AuthError> {
        if kind == TokenKind::Runtime {
            return Err(AuthError::Invalid(
                "a runtime token comes from registering".to_owned(),
            ));
        }
        self.issue_for(kind, label, ttl_ms, None).await
    }

    async fn issue_for(
        &self,
        kind: TokenKind,
        label: &str,
        ttl_ms: Option<i64>,
        runtime: Option<String>,
    ) -> Result<IssuedToken, AuthError> {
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
        match record.kind {
            TokenKind::Admin => Ok(Principal::Admin { token: record.id }),
            TokenKind::User => Ok(Principal::User { token: record.id }),
            TokenKind::Registration => Ok(Principal::Registration { token: record.id }),
            TokenKind::Runtime => {
                let id = record.runtime.ok_or(AuthError::Unauthorized)?;
                let runtime = self
                    .store
                    .runtime(&id)
                    .await?
                    .filter(|runtime| runtime.deregistered_at.is_none())
                    .ok_or(AuthError::Unauthorized)?;
                Ok(Principal::Runtime {
                    token: record.id,
                    runtime_id: runtime.id,
                    name: runtime.name,
                })
            }
        }
    }

    /// Whether the principal's token (and, for a runtime, its registration) is still good: the
    /// check a long request makes again while it waits.
    ///
    /// # Errors
    /// [`AuthError::Unauthorized`] once the token was revoked or expired, or the runtime left.
    pub async fn still_valid(&self, principal: &Principal) -> Result<(), AuthError> {
        let (Principal::Admin { token }
        | Principal::User { token }
        | Principal::Registration { token }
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
        let Principal::Registration { token } = self.authenticate(secret).await? else {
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
            registered_at: now,
            last_seen_at: now,
            deregistered_at: None,
        };
        // The name and the token are settled together: a taken name never spends the token.
        if !self.store.register_runtime(&token, &runtime, now).await? {
            return Err(AuthError::Unauthorized);
        }
        let token = self
            .issue_for(
                TokenKind::Runtime,
                &runtime.name,
                None,
                Some(runtime.id.clone()),
            )
            .await?;
        self.bus.publish(DomainEvent::RuntimeOnline {
            runtime: runtime.name.clone(),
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
        let found = self
            .store
            .runtimes()
            .await?
            .into_iter()
            .find(|runtime| runtime.id == id_or_name || runtime.name == id_or_name)
            .ok_or_else(|| WorkError::NotFound {
                kind: "runtime",
                id: id_or_name.to_owned(),
            })?;
        self.deregister(plane, &found.id).await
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
        let now = self.clock.now_ms();
        Ok(self
            .store
            .runtimes()
            .await?
            .into_iter()
            .map(|runtime| RuntimeView {
                online: now - runtime.last_seen_at <= ONLINE_WINDOW_MS,
                runtime,
            })
            .collect())
    }
}
