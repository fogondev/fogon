use async_trait::async_trait;

use super::model::{RuntimeRecord, TokenKind, TokenRecord};
use crate::work::application::WorkError;
use crate::work::domain::WorkspaceName;

/// Makes and hashes secrets. The adapter owns the randomness and the hash function (the core has
/// no crypto): a secret is 256 random bits, so a fast hash is enough.
pub trait TokenCrypto: Send + Sync {
    /// A new secret for a token of this kind.
    fn generate(&self, kind: TokenKind) -> String;

    /// The hash that is stored and looked up.
    fn hash(&self, secret: &str) -> String;
}

/// Where tokens and the registry of runtimes live.
#[async_trait]
pub trait AuthStore: Send + Sync {
    /// Whether a workspace exists: [`AuthService`](super::AuthService) checks it before it issues
    /// a token in one, so a token never names a workspace that is not there.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn workspace_exists(&self, name: &WorkspaceName) -> Result<bool, WorkError>;

    /// Stores a token.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when the id or the hash exists; [`WorkError::Unavailable`].
    async fn insert_token(&self, token: &TokenRecord) -> Result<(), WorkError>;

    /// The token with this hash.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn token_by_hash(&self, hash: &str) -> Result<Option<TokenRecord>, WorkError>;

    /// The token with this id.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn token(&self, id: &str) -> Result<Option<TokenRecord>, WorkError>;

    /// Marks a registration token used, atomically: `true` for the one caller that got there
    /// first while it was usable, `false` for any other.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn consume_registration(&self, id: &str, now: i64) -> Result<bool, WorkError>;

    /// Registers a runtime in one step: spends the registration token and adds the runtime, or
    /// does neither. `false` when the token is not usable (it is left as it was).
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when a registered runtime has the name; the token is not spent.
    async fn register_runtime(
        &self,
        token_id: &str,
        runtime: &RuntimeRecord,
        now: i64,
    ) -> Result<bool, WorkError>;

    /// Revokes a token; `false` when there is none (or it was revoked already).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn revoke_token(&self, id: &str, now: i64) -> Result<bool, WorkError>;

    /// Revokes every token of a runtime.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn revoke_runtime_tokens(&self, runtime_id: &str, now: i64) -> Result<(), WorkError>;

    /// Adds a runtime to the registry.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when a registered runtime has the name.
    async fn insert_runtime(&self, runtime: &RuntimeRecord) -> Result<(), WorkError>;

    /// A runtime by id (also one that left).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn runtime(&self, id: &str) -> Result<Option<RuntimeRecord>, WorkError>;

    /// The runtimes that have not left, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn runtimes(&self) -> Result<Vec<RuntimeRecord>, WorkError>;

    /// Sets the public key of a registered runtime; `false` when it is not registered.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn set_runtime_key(&self, id: &str, public_key: &str) -> Result<bool, WorkError>;

    /// Records that the runtime was heard from.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn touch_runtime(&self, id: &str, now: i64) -> Result<(), WorkError>;

    /// Marks the runtime as gone; `false` when it was not registered.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn deregister_runtime(&self, id: &str, now: i64) -> Result<bool, WorkError>;
}
