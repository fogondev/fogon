use super::super::audit::{Actor, ActorKind};
use super::error::AuthError;
use crate::work::domain::WorkspaceName;

/// Runtimes seen within this long are online (three heartbeats).
pub const ONLINE_WINDOW_MS: i64 = 45_000;

/// The five kinds of token (D129, D140).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TokenKind {
    /// The orchestrator's own: belongs to no workspace, creates workspaces and acts as the
    /// administrator of every one.
    Operator,
    /// A person's or `fogond`'s token that also manages tokens, within its workspace.
    Admin,
    /// A workspace's member (`member` in D140; the stored and wire name stays `user`): a person's
    /// or `fogond`'s token for the user routes of its workspace.
    User,
    /// A runtime's token: the runtime routes and the runs it holds.
    Runtime,
    /// Single use, with an expiry; the runtime trades it for its own token.
    Registration,
}

impl TokenKind {
    /// The name stored and shown.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Operator => "operator",
            Self::Admin => "admin",
            Self::User => "user",
            Self::Runtime => "runtime",
            Self::Registration => "registration",
        }
    }

    /// Reads a stored name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        [
            Self::Operator,
            Self::Admin,
            Self::User,
            Self::Runtime,
            Self::Registration,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == name)
    }
}

/// A token as stored: never the secret, only its hash.
#[derive(Clone, PartialEq, Eq)]
pub struct TokenRecord {
    /// Its id (what an administrator revokes by).
    pub id: String,
    /// Its kind.
    pub kind: TokenKind,
    /// A name for people ("fogond on the Mac").
    pub label: String,
    /// The hash of the secret.
    pub hash: String,
    /// The runtime it belongs to (a runtime token).
    pub runtime: Option<String>,
    /// The workspace it belongs to: every kind has one but the operator's (`None`).
    pub workspace: Option<WorkspaceName>,
    /// When it was issued, Unix milliseconds.
    pub created_at: i64,
    /// When it stops working.
    pub expires_at: Option<i64>,
    /// When it was used (a registration token, once).
    pub used_at: Option<i64>,
    /// When it was revoked.
    pub revoked_at: Option<i64>,
}

impl std::fmt::Debug for TokenRecord {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenRecord")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("label", &self.label)
            .field("hash", &"***")
            .finish_non_exhaustive()
    }
}

impl TokenRecord {
    /// Whether it can still authenticate at `now`.
    #[must_use]
    pub fn usable(&self, now: i64) -> bool {
        self.revoked_at.is_none()
            && self.expires_at.is_none_or(|at| at > now)
            && (self.kind != TokenKind::Registration || self.used_at.is_none())
    }
}

/// A runtime in the registry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeRecord {
    /// Its id.
    pub id: String,
    /// Its name; the lease and the profile's `runtime` use it. Unique among registered runtimes.
    pub name: String,
    /// What it offers: labels a profile may ask for.
    pub labels: Vec<String>,
    /// The providers it can run.
    pub providers: Vec<String>,
    /// The launchers it has (`host`, `docker`, `sbx`).
    pub launchers: Vec<String>,
    /// How many runs it runs at once.
    pub capacity: u32,
    /// The workspace it belongs to: the one of the registration token it registered with.
    pub workspace: WorkspaceName,
    /// Its public `age` key (S6, D143): what clients encrypt the secrets of its runs to. None
    /// until the runtime gives one. Not a secret.
    pub public_key: Option<String>,
    /// When it registered.
    pub registered_at: i64,
    /// The last time it claimed or sent a heartbeat.
    pub last_seen_at: i64,
    /// When it left.
    pub deregistered_at: Option<i64>,
}

/// What a runtime says about itself when it registers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisterRuntime {
    /// Its name.
    pub name: String,
    /// Its labels.
    pub labels: Vec<String>,
    /// Its providers.
    pub providers: Vec<String>,
    /// Its launchers.
    pub launchers: Vec<String>,
    /// How many runs at once.
    pub capacity: u32,
    /// Its public `age` key, when it has one (see [`check_public_key`]).
    pub public_key: Option<String>,
}

/// Checks the public key of a runtime: an `age` X25519 recipient, `age1` and 58 lowercase letters
/// and digits. The orchestrator only stores it; a key that does not parse as one is the client's
/// problem, but a text that cannot be a key is refused here.
///
/// # Errors
/// [`AuthError::Invalid`] when it is not shaped like one.
pub fn check_public_key(key: &str) -> Result<(), AuthError> {
    let shaped = key.len() == 62
        && key.starts_with("age1")
        && key
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if shaped {
        Ok(())
    } else {
        Err(AuthError::Invalid(
            "the public key is an age recipient: `age1` and 58 lowercase letters and digits"
                .to_owned(),
        ))
    }
}

impl RegisterRuntime {
    /// Checks the request.
    ///
    /// # Errors
    /// [`AuthError::Invalid`] naming the first rule it breaks.
    pub fn validate(&self) -> Result<(), AuthError> {
        let name_ok = (1..=64).contains(&self.name.len())
            && self
                .name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
        if !name_ok {
            return Err(AuthError::Invalid(
                "the name is 1 to 64 characters of letters, digits, '.', '_' or '-'".to_owned(),
            ));
        }
        if self.providers.is_empty() || self.providers.len() > 8 {
            return Err(AuthError::Invalid("1 to 8 providers".to_owned()));
        }
        if self.labels.len() > 16 || self.launchers.len() > 8 {
            return Err(AuthError::Invalid(
                "at most 16 labels and 8 launchers".to_owned(),
            ));
        }
        let long = |list: &[String]| {
            list.iter().any(|item| {
                item.is_empty() || item.len() > 64 || item.chars().any(char::is_control)
            })
        };
        if long(&self.labels) || long(&self.providers) || long(&self.launchers) {
            return Err(AuthError::Invalid(
                "each label, provider and launcher is 1 to 64 characters".to_owned(),
            ));
        }
        if !(1..=64).contains(&self.capacity) {
            return Err(AuthError::Invalid("the capacity is 1 to 64".to_owned()));
        }
        if let Some(key) = &self.public_key {
            check_public_key(key)?;
        }
        Ok(())
    }
}

/// Who a valid token says is calling.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Principal {
    /// The operator: no workspace, and an administrator in every one.
    Operator {
        /// The token's id.
        token: String,
        /// The token's label: who the audit trail names.
        label: String,
    },
    /// An administrator of a workspace.
    Admin {
        /// The token's id.
        token: String,
        /// The token's label: who the audit trail names.
        label: String,
        /// Its workspace.
        workspace: WorkspaceName,
    },
    /// A member of a workspace.
    User {
        /// The token's id.
        token: String,
        /// The token's label: who the audit trail names.
        label: String,
        /// Its workspace.
        workspace: WorkspaceName,
    },
    /// A registered runtime.
    Runtime {
        /// The id of the token it called with.
        token: String,
        /// The token's label.
        label: String,
        /// The runtime's id.
        runtime_id: String,
        /// Its name: the owner of the leases.
        name: String,
        /// The workspace it belongs to.
        workspace: WorkspaceName,
    },
    /// Someone with a registration token, who may only register.
    Registration {
        /// The token's id.
        token: String,
        /// The token's label.
        label: String,
        /// The workspace the runtime will belong to.
        workspace: WorkspaceName,
    },
}

impl Principal {
    /// Its workspace; none for the operator.
    #[must_use]
    pub fn workspace(&self) -> Option<&WorkspaceName> {
        match self {
            Self::Operator { .. } => None,
            Self::Admin { workspace, .. }
            | Self::User { workspace, .. }
            | Self::Runtime { workspace, .. }
            | Self::Registration { workspace, .. } => Some(workspace),
        }
    }

    /// The id of the token it called with.
    #[must_use]
    pub fn token_id(&self) -> &str {
        match self {
            Self::Operator { token, .. }
            | Self::Admin { token, .. }
            | Self::User { token, .. }
            | Self::Runtime { token, .. }
            | Self::Registration { token, .. } => token,
        }
    }

    /// The label of the token it called with.
    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Operator { label, .. }
            | Self::Admin { label, .. }
            | Self::User { label, .. }
            | Self::Runtime { label, .. }
            | Self::Registration { label, .. } => label,
        }
    }

    /// Who this is for the audit trail: today a token, later a user of an SSO who maps to a
    /// membership with a role (D140).
    #[must_use]
    pub fn actor(&self) -> Actor {
        let kind = match self {
            Self::Operator { .. } => ActorKind::Operator,
            Self::Admin { .. } => ActorKind::Admin,
            Self::User { .. } => ActorKind::Member,
            Self::Runtime { .. } => ActorKind::Runtime,
            Self::Registration { .. } => ActorKind::Registration,
        };
        Actor {
            kind,
            id: self.token_id().to_owned(),
            label: self.label().to_owned(),
        }
    }

    /// The workspace a route that names none works in: its own, or `default` for the operator.
    #[must_use]
    pub fn workspace_or_default(&self) -> WorkspaceName {
        self.workspace().cloned().unwrap_or_default()
    }
}

/// What a route asks of the caller.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    /// Registering a runtime.
    Registration,
    /// The runtime routes.
    Runtime,
    /// The user routes.
    User,
    /// The token routes.
    Admin,
}

/// Whether `principal` may reach a route that needs `access`, whatever its workspace: an
/// administrator (and the operator) may do what a user does; a runtime or a registration token
/// reaches only its own kind of route. [`authorize_in`] adds the workspace.
///
/// # Errors
/// [`AuthError::Forbidden`] when it may not.
pub fn authorize(principal: &Principal, access: Access) -> Result<(), AuthError> {
    let allowed = matches!(
        (principal, access),
        (
            Principal::Operator { .. } | Principal::Admin { .. },
            Access::Admin | Access::User
        ) | (Principal::User { .. }, Access::User)
            | (Principal::Runtime { .. }, Access::Runtime)
            | (Principal::Registration { .. }, Access::Registration)
    );
    if allowed {
        Ok(())
    } else {
        Err(AuthError::Forbidden)
    }
}

/// Whether `principal` may reach a route of `workspace` that needs `access` (D140): the access
/// level as in [`authorize`], and the principal belongs to that workspace. The operator belongs
/// to none and passes in every one.
///
/// # Errors
/// [`AuthError::Forbidden`] when it may not.
pub fn authorize_in(
    principal: &Principal,
    access: Access,
    workspace: &WorkspaceName,
) -> Result<(), AuthError> {
    authorize(principal, access)?;
    match principal.workspace() {
        None => Ok(()),
        Some(own) if own == workspace => Ok(()),
        Some(_) => Err(AuthError::Forbidden),
    }
}
