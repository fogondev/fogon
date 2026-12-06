//! Which keychain the commands use: the system's, or in debug builds with the
//! `test-credential-store` feature, a directory of dummy entries for the tests of the binary.

use std::io::Write;

use fogon_core::factory::application::CredentialStore;
use fogon_keyring::KeyringStore;

#[cfg(all(feature = "test-credential-store", not(debug_assertions)))]
compile_error!(
    "the `test-credential-store` feature keeps tokens as plain files and must never be built into a release binary"
);

/// The keychain of this run.
///
/// With the `test-credential-store` feature **and** `debug_assertions`, `FOGON_TEST_CREDENTIAL_STORE=<dir>`
/// selects the test store, and a warning says so on `err`. A release binary has no code path to
/// it, whatever the features: building the feature without `debug_assertions` does not compile.
pub(crate) fn open(err: &mut dyn Write) -> Box<dyn CredentialStore> {
    #[cfg(all(feature = "test-credential-store", debug_assertions))]
    if let Some(dir) = std::env::var_os("FOGON_TEST_CREDENTIAL_STORE") {
        crate::say(
            err,
            &format!(
                "warning: using the test keychain in {} (FOGON_TEST_CREDENTIAL_STORE): tokens are stored as plain files",
                dir.to_string_lossy()
            ),
        );
        return Box::new(test_store::DirectoryStore::new(dir.into()));
    }
    #[cfg(not(all(feature = "test-credential-store", debug_assertions)))]
    let _ = err;
    Box::new(KeyringStore::new())
}

#[cfg(all(feature = "test-credential-store", debug_assertions))]
mod test_store {
    //! Entries as files in a directory, holding only the dummy values the tests generate.

    use std::fmt::Write as _;
    use std::io::Write as _;
    use std::path::PathBuf;

    use fogon_core::factory::application::{CredentialError, CredentialKey, CredentialStore};
    use fogon_core::shared::domain::Secret;

    /// `FOGON_TEST_CREDENTIAL_STORE_FAIL=unavailable|denied|failed` makes every operation fail.
    pub(super) struct DirectoryStore {
        dir: PathBuf,
    }

    impl DirectoryStore {
        pub(super) fn new(dir: PathBuf) -> Self {
            Self { dir }
        }

        fn begin(&self, call: &str, key: &CredentialKey) -> Result<(), CredentialError> {
            if let Ok(mut log) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(self.dir.join("calls.log"))
            {
                let _ = writeln!(log, "{call} {}", key.service());
            }
            match std::env::var("FOGON_TEST_CREDENTIAL_STORE_FAIL").as_deref() {
                Ok("unavailable") => Err(CredentialError::Unavailable),
                Ok("denied") => Err(CredentialError::Denied),
                Ok("failed") => Err(CredentialError::Failed),
                _ => Ok(()),
            }
        }

        fn file(&self, key: &CredentialKey) -> PathBuf {
            let name = key.account().bytes().fold(String::new(), |mut hex, byte| {
                let _ = write!(hex, "{byte:02x}");
                hex
            });
            self.dir.join(format!("entry-{name}"))
        }
    }

    impl CredentialStore for DirectoryStore {
        fn get(&self, key: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
            self.begin("get", key)?;
            match std::fs::read_to_string(self.file(key)) {
                Ok(value) => Ok(Some(Secret::new(value))),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(_) => Err(CredentialError::Failed),
            }
        }

        fn set(&self, key: &CredentialKey, secret: &Secret) -> Result<(), CredentialError> {
            self.begin("set", key)?;
            std::fs::write(self.file(key), secret.expose()).map_err(|_| CredentialError::Failed)
        }

        fn delete(&self, key: &CredentialKey) -> Result<bool, CredentialError> {
            self.begin("delete", key)?;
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
