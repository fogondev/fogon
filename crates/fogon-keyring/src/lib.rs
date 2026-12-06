//! OS keychain adapter: implements the `CredentialStore` port of `fogon-core` (ADR 0006).
//!
//! The macOS Keychain and the Linux Secret Service are reached through `keyring-core`; on any
//! other target the store reports `Unavailable`. Library errors can carry the bytes of the
//! secret, so they are mapped to the three fixed kinds of `CredentialError` and never displayed.
//!
//! Logging: if a `log` or `tracing` subscriber is ever installed in a Fogón binary, it must filter
//! out the `keyring*` targets, because library messages can carry entry data.

use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use fogon_core::factory::application::{CredentialError, CredentialKey, CredentialStore};
use fogon_core::shared::domain::Secret;
use keyring_core::{Entry, api};

/// The system keychain of the machine Fogón runs on.
///
/// The connection to the keychain is made on first use, so building the value never prompts the
/// user nor touches the keychain.
#[derive(Default)]
pub struct KeyringStore {
    store: OnceLock<Result<Arc<api::CredentialStore>, CredentialError>>,
}

impl KeyringStore {
    /// A store that connects to the system keychain when first used.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn entry(&self, key: &CredentialKey) -> Result<Entry, CredentialError> {
        let store = self
            .store
            .get_or_init(platform::open)
            .as_ref()
            .map_err(|reason| *reason)?;
        Entry::new_in_store(store, key.service(), key.account()).map_err(map_error)
    }
}

impl CredentialStore for KeyringStore {
    fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
        match self.entry(key)?.get_password() {
            Ok(value) => Ok(Some(Secret::new(value))),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(map_error(error)),
        }
    }

    fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError> {
        let entry = self.entry(key)?;
        entry.set_password(secret.expose()).map_err(map_error)?;
        // The label is cosmetic: a store that cannot set it is still correct.
        let _ = entry.update_attributes(&HashMap::from([("label", key.label())]));
        Ok(())
    }

    fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) => Ok(true),
            Err(keyring_core::Error::NoEntry) => Ok(false),
            Err(error) => Err(map_error(error)),
        }
    }

    fn name(&self) -> &'static str {
        platform::NAME
    }
}

/// Maps a library error to a fixed kind. The error itself is dropped: it can hold the secret.
fn map_error(error: keyring_core::Error) -> CredentialError {
    match error {
        keyring_core::Error::NoStorageAccess(_) | keyring_core::Error::NoDefaultStore => {
            CredentialError::Unavailable
        }
        // macOS: -128 `errSecUserCanceled` and -25293 `errSecAuthFailed` are the user's "Deny".
        // The `Display` of the platform error prints its message, not its code; `Debug` has both.
        keyring_core::Error::PlatformFailure(source) if refused(&format!("{source:?}")) => {
            CredentialError::Denied
        }
        _ => CredentialError::Failed,
    }
}

/// Whether the `Debug` text of a platform error carries the status code of the user refusing
/// access. Looked at, never shown.
///
/// Only the first `Error { code: <n>` counts, so text of the OS message after it is never read.
fn refused(debug: &str) -> bool {
    const PREFIX: &str = "Error { code: ";
    let Some(start) = debug.find(PREFIX).map(|at| at + PREFIX.len()) else {
        return false;
    };
    let rest = &debug[start..];
    let end = rest
        .char_indices()
        .find(|&(at, c)| !(c.is_ascii_digit() || (at == 0 && c == '-')))
        .map_or(rest.len(), |(at, _)| at);
    matches!(rest[..end].parse::<i32>(), Ok(-128 | -25293))
}

#[cfg(target_os = "macos")]
mod platform {
    use std::sync::Arc;

    use fogon_core::factory::application::CredentialError;
    use keyring_core::api;

    pub(super) const NAME: &str = "the macOS Keychain";

    pub(super) fn open() -> Result<Arc<api::CredentialStore>, CredentialError> {
        let store = apple_native_keyring_store::keychain::Store::new()
            .map_err(|_| CredentialError::Unavailable)?;
        Ok(store)
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use std::sync::Arc;

    use fogon_core::factory::application::CredentialError;
    use keyring_core::api;

    pub(super) const NAME: &str = "the Secret Service";

    pub(super) fn open() -> Result<Arc<api::CredentialStore>, CredentialError> {
        let store = zbus_secret_service_keyring_store::Store::new()
            .map_err(|_| CredentialError::Unavailable)?;
        Ok(store)
    }
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
mod platform {
    use std::sync::Arc;

    use fogon_core::factory::application::CredentialError;
    use keyring_core::api;

    pub(super) const NAME: &str = "the system keychain";

    pub(super) fn open() -> Result<Arc<api::CredentialStore>, CredentialError> {
        Err(CredentialError::Unavailable)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn platform_failure(text: &str) -> keyring_core::Error {
        keyring_core::Error::PlatformFailure(text.into())
    }

    #[test]
    fn a_locked_or_missing_keychain_is_unavailable() {
        let locked = keyring_core::Error::NoStorageAccess("locked".into());
        assert_eq!(map_error(locked), CredentialError::Unavailable);
        assert_eq!(
            map_error(keyring_core::Error::NoDefaultStore),
            CredentialError::Unavailable
        );
    }

    #[test]
    fn the_users_refusal_is_denied() {
        for text in [
            r#"Error { code: -128, message: "User canceled the operation." }"#,
            r#"Error { code: -25293, message: "The user name or passphrase you entered is not correct." }"#,
        ] {
            assert_eq!(map_error(platform_failure(text)), CredentialError::Denied);
        }
    }

    #[test]
    fn only_the_exact_status_codes_are_a_refusal() {
        for text in [
            r#"Error { code: -1280, message: "x" }"#,
            "Error { code: -12800 }",
            "Error { code: 128 }",
            "Error { code: -61 }",
            "Error { code: -, message: \"x\" }",
            "Error { code: 99999999999999999999 }",
            // No code at all, or a code only in the message text after the first one.
            "OSStatus -128",
            "a message with code: -128 in it",
            r#"Error { code: -61, message: "Error { code: -128 }" }"#,
        ] {
            assert_eq!(
                map_error(platform_failure(text)),
                CredentialError::Failed,
                "{text}"
            );
        }
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn a_real_macos_user_cancel_is_denied() {
        for (code, expected) in [
            (-128, CredentialError::Denied),
            (-25293, CredentialError::Denied),
            (-61, CredentialError::Failed),
        ] {
            let source = security_framework::base::Error::from_code(code);
            let error = keyring_core::Error::PlatformFailure(Box::new(source));
            assert_eq!(map_error(error), expected, "{code}");
        }
    }

    #[test]
    fn anything_else_is_a_failure_that_never_echoes_the_library() {
        for error in [
            platform_failure("OSStatus -50"),
            keyring_core::Error::BadEncoding(b"distinctive-secret".to_vec()),
            keyring_core::Error::Invalid("service".into(), "distinctive-secret".into()),
        ] {
            let mapped = map_error(error);
            assert_eq!(mapped, CredentialError::Failed);
            assert!(!mapped.to_string().contains("distinctive-secret"));
        }
    }

    #[test]
    fn building_the_store_touches_no_keychain_and_names_it() {
        let store = KeyringStore::new();
        assert!(store.name().starts_with("the "));
    }
}
