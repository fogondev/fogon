//! Which keychain `fogond` reads the orchestrator token from: the system's, or in debug builds
//! with the `test-credential-store` feature, a directory of dummy entries for the tests.

use fogon_core::factory::application::CredentialStore;
use fogon_keyring::KeyringStore;

#[cfg(all(feature = "test-credential-store", not(debug_assertions)))]
compile_error!(
    "the `test-credential-store` feature keeps tokens as plain files and must never be built into a release binary"
);

/// The keychain of this run. `FOGON_TEST_CREDENTIAL_STORE=<dir>` selects the test store, only in
/// a debug build with the feature; a release binary has no code path to it.
pub(crate) fn open() -> Box<dyn CredentialStore> {
    #[cfg(all(feature = "test-credential-store", debug_assertions))]
    if let Some(dir) = std::env::var_os("FOGON_TEST_CREDENTIAL_STORE") {
        return Box::new(test_store::DirectoryStore(dir.into()));
    }
    Box::new(KeyringStore::new())
}

#[cfg(all(feature = "test-credential-store", debug_assertions))]
mod test_store {
    //! Entries as files in a directory, holding only the dummy values the tests generate.

    use std::fmt::Write as _;
    use std::path::PathBuf;

    use fogon_core::factory::application::{CredentialError, CredentialKey, CredentialStore};
    use fogon_core::shared::domain::Secret;

    pub(super) struct DirectoryStore(pub(super) PathBuf);

    impl DirectoryStore {
        fn file(&self, key: &CredentialKey) -> PathBuf {
            let name = key.account().bytes().fold(String::new(), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            });
            self.0.join(format!("entry-{name}"))
        }
    }

    impl CredentialStore for DirectoryStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
            match std::fs::read_to_string(self.file(key)) {
                Ok(value) => Ok(Some(Secret::new(value))),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(_) => Err(CredentialError::Failed),
            }
        }

        fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError> {
            std::fs::write(self.file(key), secret.expose()).map_err(|_| CredentialError::Failed)
        }

        fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError> {
            match std::fs::remove_file(self.file(key)) {
                Ok(()) => Ok(true),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(false),
                Err(_) => Err(CredentialError::Failed),
            }
        }

        fn name(&self) -> &'static str {
            "the test keychain"
        }
    }
}
