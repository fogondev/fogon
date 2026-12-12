//! The system keychain port and the resolution of the orchestrator's token.

use crate::shared::domain::Secret;

/// The service name of every Fogón entry in the keychain.
const SERVICE: &str = "dev.fogon.orchestrator";

/// Where one token lives in the keychain: one entry per orchestrator, by its normalized base URL.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CredentialKey {
    service: &'static str,
    account: String,
    label: &'static str,
}

impl CredentialKey {
    /// The entry of the orchestrator at `base_url` (already normalized: no trailing `/`).
    #[must_use]
    pub fn orchestrator(base_url: &str) -> Self {
        Self {
            service: SERVICE,
            account: base_url.to_owned(),
            label: "Fogón: orchestrator token",
        }
    }

    /// The service of the entry.
    #[must_use]
    pub fn service(&self) -> &'static str {
        self.service
    }

    /// The account of the entry: the normalized base URL.
    #[must_use]
    pub fn account(&self) -> &str {
        &self.account
    }

    /// The label a keychain shows for the entry.
    #[must_use]
    pub fn label(&self) -> &'static str {
        self.label
    }
}

/// Why the keychain could not do what was asked. It never carries a value: a library's own
/// message can contain the secret's bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CredentialError {
    /// There is no keychain to talk to (locked, no D-Bus session, no Secret Service).
    #[error("the keychain is not available")]
    Unavailable,
    /// The user refused access.
    #[error("access was denied")]
    Denied,
    /// Any other failure.
    #[error("the keychain reported an error")]
    Failed,
}

/// Port to the operating system's keychain (ADR 0006).
pub trait CredentialStore {
    /// The token stored under `key`, if any.
    ///
    /// # Errors
    ///
    /// [`CredentialError`] when the keychain cannot answer.
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError>;

    /// Stores `secret` under `key`, replacing what was there.
    ///
    /// # Errors
    ///
    /// [`CredentialError`] when the keychain cannot store it.
    fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError>;

    /// Removes the entry; whether it existed.
    ///
    /// # Errors
    ///
    /// [`CredentialError`] when the keychain cannot remove it.
    fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError>;

    /// How to call the keychain in messages ("the macOS Keychain", "the Secret Service").
    fn name(&self) -> &'static str;
}

/// Where a resolved token came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenOrigin {
    /// An environment variable, by name.
    Environment(String),
    /// The keychain, by its name.
    Store(String),
}

impl TokenOrigin {
    /// The text of `fogon doctor`'s `credentials:` line.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Environment(variable) => format!("token from environment variable {variable}"),
            Self::Store(store) => format!("token from {store}"),
        }
    }
}

/// A token and where it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedToken {
    /// The token.
    pub secret: Secret,
    /// Where it was read.
    pub origin: TokenOrigin,
}

/// The variable that overrides the keychain: a deployment that has no keychain sets it.
pub const TOKEN_VARIABLE: &str = "FOGON_ORCHESTRATOR_TOKEN";

/// Why a token could not be found. The messages hold no secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TokenError {
    /// Nothing stored for this orchestrator.
    #[error(
        "no token for {host}: run 'fogon login', or set the environment variable FOGON_ORCHESTRATOR_TOKEN"
    )]
    Missing {
        /// The host the token would be for.
        host: String,
    },
    /// The keychain could not be read.
    #[error("cannot read the token from {store}: {reason}")]
    Unreadable {
        /// The keychain's name.
        store: String,
        /// Why.
        reason: CredentialError,
    },
}

/// The user token of the orchestrator at `key`: `from_environment` (the value of
/// [`TOKEN_VARIABLE`], when set) or else the keychain entry. The keychain is never read when the
/// variable is set.
///
/// # Errors
///
/// [`TokenError`] when the keychain has nothing for `key` or cannot be read.
pub fn resolve_token(
    from_environment: Option<Secret>,
    key: &CredentialKey,
    host: &str,
    store: &dyn CredentialStore,
) -> Result<ResolvedToken, TokenError> {
    if let Some(secret) = from_environment {
        return Ok(ResolvedToken {
            secret,
            origin: TokenOrigin::Environment(TOKEN_VARIABLE.to_owned()),
        });
    }
    match store.get(key) {
        Ok(Some(secret)) => Ok(ResolvedToken {
            secret,
            origin: TokenOrigin::Store(store.name().to_owned()),
        }),
        Ok(None) => Err(TokenError::Missing {
            host: host.to_owned(),
        }),
        Err(reason) => Err(TokenError::Unreadable {
            store: store.name().to_owned(),
            reason,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::application::test_support::FakeCredentialStore;

    const TOKEN: &str = "distinctive-store-token";
    const URL: &str = "https://fogon.example.com";

    #[test]
    fn a_variable_wins_and_the_store_is_never_read() {
        let store = FakeCredentialStore::holding(URL, TOKEN);
        let key = CredentialKey::orchestrator(URL);
        let resolved = resolve_token(Some(Secret::new("from-env")), &key, "host", &store).unwrap();
        assert_eq!(resolved.secret.expose(), "from-env");
        assert_eq!(
            resolved.origin.describe(),
            "token from environment variable FOGON_ORCHESTRATOR_TOKEN"
        );
        assert_eq!(store.calls(), Vec::<&str>::new());
    }

    #[test]
    fn without_a_variable_the_entry_of_that_url_is_used() {
        let store = FakeCredentialStore::holding(URL, TOKEN);
        let key = CredentialKey::orchestrator(URL);
        let resolved = resolve_token(None, &key, "host", &store).unwrap();
        assert_eq!(resolved.secret.expose(), TOKEN);
        assert_eq!(resolved.origin.describe(), "token from the fake keychain");
    }

    #[test]
    fn the_token_of_another_host_is_never_handed_over() {
        let store = FakeCredentialStore::holding(URL, TOKEN);
        let key = CredentialKey::orchestrator("https://evil.example.com");
        let error = resolve_token(None, &key, "evil.example.com", &store).unwrap_err();
        assert_eq!(
            error.to_string(),
            "no token for evil.example.com: run 'fogon login', or set the environment variable FOGON_ORCHESTRATOR_TOKEN"
        );
    }

    #[test]
    fn a_keychain_that_fails_says_why_without_a_value() {
        for (reason, text) in [
            (
                CredentialError::Unavailable,
                "cannot read the token from the fake keychain: the keychain is not available",
            ),
            (
                CredentialError::Denied,
                "cannot read the token from the fake keychain: access was denied",
            ),
            (
                CredentialError::Failed,
                "cannot read the token from the fake keychain: the keychain reported an error",
            ),
        ] {
            let store = FakeCredentialStore::failing(reason);
            let key = CredentialKey::orchestrator(URL);
            let error = resolve_token(None, &key, "host", &store).unwrap_err();
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn the_key_names_the_service_account_and_label() {
        let key = CredentialKey::orchestrator(URL);
        assert_eq!(key.service(), "dev.fogon.orchestrator");
        assert_eq!(key.account(), URL);
        assert_eq!(key.label(), "Fogón: orchestrator token");
    }
}
