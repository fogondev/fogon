//! Where the runtime finds its own token when it serves (D143): the keychain when it has one, else
//! the systemd credential `fogon-runtime-token`, else a file passed explicitly with
//! `--token-file`. There is no default file path, and a token is never an argument.

use std::path::{Path, PathBuf};

use fogon_core::factory::application::{CredentialKey, CredentialStore};
use fogon_core::shared::domain::Secret;

use crate::orchestrator::keychain_problem;

/// The name of the systemd credential: `LoadCredential=fogon-runtime-token:<file>` makes it
/// `$CREDENTIALS_DIRECTORY/fogon-runtime-token`.
pub(crate) const CREDENTIAL_NAME: &str = "fogon-runtime-token";

/// The name of the systemd credential with the runtime's private key (S6).
pub(crate) const KEY_CREDENTIAL_NAME: &str = "fogon-runtime-key";

/// The most a token file may hold (a token is a few dozen bytes).
const MAX_TOKEN_BYTES: u64 = 4096;

/// Where a token came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Source {
    Keychain,
    SystemdCredential,
    TokenFile,
}

impl Source {
    /// How `fogon runtime status` says it.
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Self::Keychain => "stored in the keychain",
            Self::SystemdCredential => "from the systemd credential",
            Self::TokenFile => "from the token file",
        }
    }
}

/// What the chain reads from.
pub(crate) struct Chain<'a> {
    pub(crate) store: &'a dyn CredentialStore,
    pub(crate) key: &'a CredentialKey,
    /// `$CREDENTIALS_DIRECTORY`, when set.
    pub(crate) credentials_dir: Option<PathBuf>,
    /// `--token-file`, only when given.
    pub(crate) token_file: Option<&'a Path>,
    /// The user id of this process; asked only when a token file is read.
    pub(crate) current_uid: &'a dyn Fn() -> Option<u32>,
}

/// The directory systemd put the credentials in, when this process has one.
pub(crate) fn credentials_dir_from_env() -> Option<PathBuf> {
    std::env::var_os("CREDENTIALS_DIRECTORY")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

/// The runtime's token: the keychain, else the systemd credential, else `--token-file`.
///
/// # Errors
///
/// A message that says what is wrong without carrying a token: the keychain has none and neither
/// has anything else (the message lists the three ways), or a credential/file that was given is
/// not usable.
pub(crate) fn resolve(chain: &Chain<'_>, name: &str) -> Result<(Secret, Source), String> {
    let mut keychain_note = String::new();
    match chain.store.get(chain.key) {
        Ok(Some(secret)) => return Ok((secret, Source::Keychain)),
        Ok(None) => {}
        Err(error) => {
            keychain_note = format!(
                " (the keychain could not be read: {})",
                keychain_problem(chain.store, error)
            );
        }
    }
    if let Some(dir) = &chain.credentials_dir {
        let path = dir.join(CREDENTIAL_NAME);
        if std::fs::symlink_metadata(&path).is_ok() {
            return read_credential(&path).map(|secret| (secret, Source::SystemdCredential));
        }
    }
    if let Some(file) = chain.token_file {
        return read_token_file(file, chain.current_uid).map(|secret| (secret, Source::TokenFile));
    }
    Err(format!(
        "no token for runtime {name}{keychain_note}. Give it one of three ways: \
         (1) the keychain: run `fogon runtime register`; \
         (2) a systemd credential named {CREDENTIAL_NAME} (`LoadCredential={CREDENTIAL_NAME}:<file>` \
         in the unit; it is read from $CREDENTIALS_DIRECTORY, which is not set outside a unit \
         that loads one); \
         (3) a file only you can read, passed explicitly: `--token-file <path>` (mode 0600, owned \
         by you; there is no default path)"
    ))
}

/// The runtime's private key (S6): the keychain, else the systemd credential `fogon-runtime-key`,
/// else the file of `--key-file`, read like a token file. `chain.key` is the key's keychain entry
/// and `chain.token_file` the key file.
///
/// `Ok(None)` when none of them has one: the runtime then serves without secrets.
///
/// # Errors
///
/// A message, never carrying the key, when one that was given is not usable.
pub(crate) fn resolve_key(chain: &Chain<'_>) -> Result<Option<(Secret, Source)>, String> {
    let mut keychain_note = None;
    match chain.store.get(chain.key) {
        Ok(Some(secret)) => return Ok(Some((secret, Source::Keychain))),
        Ok(None) => {}
        Err(error) => keychain_note = Some(keychain_problem(chain.store, error)),
    }
    if let Some(dir) = &chain.credentials_dir {
        let path = dir.join(KEY_CREDENTIAL_NAME);
        if std::fs::symlink_metadata(&path).is_ok() {
            return read_credential(&path).map(|secret| Some((secret, Source::SystemdCredential)));
        }
    }
    if let Some(file) = chain.token_file {
        return read_token_file(file, chain.current_uid)
            .map(|secret| Some((secret, Source::TokenFile)));
    }
    match keychain_note {
        // Unreadable keychain and nothing else: do not pretend there is no key.
        Some(note) => Err(format!("the runtime key could not be looked up: {note}")),
        None => Ok(None),
    }
}

/// A credential systemd loaded: a regular file in a directory only this service can read.
fn read_credential(path: &Path) -> Result<Secret, String> {
    // Opened once: the checks and the read go on the same file.
    let file = open_regular(path, "the systemd credential")?;
    read_secret(file, path, "the systemd credential")
}

/// Opens `path` once, without following a symbolic link and without blocking on a pipe, and
/// requires the opened file to be a regular one (D156). Nothing else is read from the path.
#[cfg(unix)]
fn open_regular(path: &Path, what: &str) -> Result<std::fs::File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    let shown = path.display();
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK | libc::O_NOCTTY)
        .open(path)
        .map_err(|error| {
            if error.raw_os_error() == Some(libc::ELOOP) {
                format!("{what} {shown} is a symbolic link: pass the path of the file itself")
            } else {
                format!("cannot read {what} {shown}: {}", error.kind())
            }
        })?;
    let meta = file
        .metadata()
        .map_err(|error| format!("cannot read {what} {shown}: {}", error.kind()))?;
    if meta.is_dir() {
        return Err(format!("{what} {shown} is a directory, not a regular file"));
    }
    if !meta.is_file() {
        return Err(format!("{what} {shown} is not a regular file"));
    }
    Ok(file)
}

#[cfg(not(unix))]
fn open_regular(path: &Path, what: &str) -> Result<std::fs::File, String> {
    Err(format!(
        "{what} {} cannot be checked on this system: use the keychain",
        path.display()
    ))
}

/// The token of `--token-file`, refusing a file that anyone else could have read or replaced.
fn read_token_file(path: &Path, current_uid: &dyn Fn() -> Option<u32>) -> Result<Secret, String> {
    let file = check_token_file(path, current_uid)?;
    read_secret(file, path, "the token file")
}

#[cfg(unix)]
/// The opened token file, once it is a regular file only this user owns and can read. The caller
/// reads from this same handle, so replacing the path after the checks changes nothing.
fn check_token_file(
    path: &Path,
    current_uid: &dyn Fn() -> Option<u32>,
) -> Result<std::fs::File, String> {
    use std::os::unix::fs::MetadataExt;
    let shown = path.display();
    let file = open_regular(path, "the token file")?;
    let meta = file
        .metadata()
        .map_err(|error| format!("cannot read the token file {shown}: {}", error.kind()))?;
    let Some(me) = current_uid() else {
        return Err(format!(
            "cannot tell which user runs this process, so the owner of the token file {shown} \
             cannot be checked"
        ));
    };
    if meta.uid() != me {
        return Err(format!(
            "the token file {shown} is owned by user {} and not by the user running this \
             process ({me})",
            meta.uid()
        ));
    }
    let mode = meta.mode() & 0o777;
    if mode & 0o077 != 0 {
        return Err(format!(
            "the token file {shown} has mode {mode:04o}: group or others can read it; run \
             `chmod 600 {shown}`"
        ));
    }
    Ok(file)
}

#[cfg(not(unix))]
fn check_token_file(path: &Path, _: &dyn Fn() -> Option<u32>) -> Result<std::fs::File, String> {
    Err(format!(
        "the token file {} cannot be checked on this system: use the keychain",
        path.display()
    ))
}

/// The content of a token file, without its trailing newline and nothing else trimmed.
fn read_secret(file: std::fs::File, path: &Path, what: &str) -> Result<Secret, String> {
    use std::io::Read;
    let shown = path.display();
    let mut text = String::new();
    file.take(MAX_TOKEN_BYTES + 1)
        .read_to_string(&mut text)
        .map_err(|error| format!("cannot read {what} {shown}: {}", error.kind()))?;
    if text.len() as u64 > MAX_TOKEN_BYTES {
        return Err(format!("{what} {shown} is too big to be a token"));
    }
    let token = text.trim_end_matches(['\n', '\r']);
    if token.is_empty() {
        return Err(format!("{what} {shown} is empty"));
    }
    Ok(Secret::new(token.to_owned()))
}

/// The user id of this process, from `id -u`: Rust's standard library has no safe call for it.
pub(crate) fn current_uid() -> Option<u32> {
    ["/usr/bin/id", "/bin/id"].iter().find_map(|program| {
        let out = std::process::Command::new(program)
            .arg("-u")
            .output()
            .ok()?;
        if !out.status.success() {
            return None;
        }
        String::from_utf8(out.stdout).ok()?.trim().parse().ok()
    })
}

#[cfg(all(test, unix))]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};

    use fogon_core::factory::application::CredentialError;

    use super::*;

    struct Fake {
        entry: Option<&'static str>,
        broken: bool,
    }

    impl CredentialStore for Fake {
        fn get(&self, _: &CredentialKey) -> Result<Option<Secret>, CredentialError> {
            if self.broken {
                return Err(CredentialError::Unavailable);
            }
            Ok(self.entry.map(|token| Secret::new(token.to_owned())))
        }
        fn set(&self, _: &CredentialKey, _: &Secret) -> Result<(), CredentialError> {
            Ok(())
        }
        fn delete(&self, _: &CredentialKey) -> Result<bool, CredentialError> {
            Ok(false)
        }
        fn name(&self) -> &'static str {
            "fake keychain"
        }
    }

    fn file(dir: &Path, name: &str, content: &str, mode: u32) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    fn run(
        store: &Fake,
        credentials_dir: Option<PathBuf>,
        token_file: Option<&Path>,
    ) -> Result<(String, Source), String> {
        let key = CredentialKey::orchestrator("runtime/x@u");
        let probe = tempfile::tempdir().unwrap();
        let uid = std::fs::metadata(probe.path()).unwrap().uid();
        let me = move || Some(uid);
        let chain = Chain {
            store,
            key: &key,
            credentials_dir,
            token_file,
            current_uid: &me,
        };
        resolve(&chain, "x").map(|(secret, source)| (secret.expose().to_owned(), source))
    }

    #[test]
    fn the_keychain_wins_over_the_credential_and_the_file() {
        let dir = tempfile::tempdir().unwrap();
        file(dir.path(), CREDENTIAL_NAME, "from-systemd", 0o400);
        let token = file(dir.path(), "t", "from-file", 0o600);
        let store = Fake {
            entry: Some("from-keychain"),
            broken: false,
        };
        let got = run(&store, Some(dir.path().into()), Some(&token)).unwrap();
        assert_eq!(got, ("from-keychain".to_owned(), Source::Keychain));
    }

    #[test]
    fn the_systemd_credential_is_used_when_the_keychain_has_nothing_and_beats_the_file() {
        let dir = tempfile::tempdir().unwrap();
        file(dir.path(), CREDENTIAL_NAME, "from-systemd\n", 0o400);
        let token = file(dir.path(), "t", "from-file", 0o600);
        for broken in [true, false] {
            let store = Fake {
                entry: None,
                broken,
            };
            let got = run(&store, Some(dir.path().into()), Some(&token)).unwrap();
            assert_eq!(got, ("from-systemd".to_owned(), Source::SystemdCredential));
        }
    }

    #[test]
    fn the_token_file_is_used_only_when_passed() {
        let dir = tempfile::tempdir().unwrap();
        let token = file(dir.path(), "t", "from-file\n", 0o600);
        let store = Fake {
            entry: None,
            broken: true,
        };
        // CREDENTIALS_DIRECTORY set but without our credential: falls through.
        let got = run(&store, Some(dir.path().into()), Some(&token)).unwrap();
        assert_eq!(got, ("from-file".to_owned(), Source::TokenFile));
        let none = run(&store, None, None).unwrap_err();
        assert!(!none.contains("from-file"));
    }

    #[test]
    fn nothing_is_an_error_that_lists_the_three_ways() {
        let store = Fake {
            entry: None,
            broken: true,
        };
        let said = run(&store, None, None).unwrap_err();
        for needle in [
            "keychain",
            "LoadCredential=fogon-runtime-token",
            "--token-file",
            "no default path",
        ] {
            assert!(said.contains(needle), "{needle}: {said}");
        }
    }

    #[test]
    fn a_token_file_that_others_can_read_is_refused_and_the_message_says_why() {
        let dir = tempfile::tempdir().unwrap();
        let store = Fake {
            entry: None,
            broken: false,
        };
        for mode in [0o644, 0o640, 0o604] {
            let token = file(dir.path(), "t", "secret-value", mode);
            let said = run(&store, None, Some(&token)).unwrap_err();
            assert!(said.contains(&format!("mode {mode:04o}")), "{said}");
            assert!(said.contains("chmod 600"), "{said}");
            assert!(!said.contains("secret-value"));
        }
        let strict = file(dir.path(), "s", "secret-value", 0o400);
        assert_eq!(run(&store, None, Some(&strict)).unwrap().0, "secret-value");
    }

    #[test]
    fn a_symlink_a_directory_and_a_file_of_another_user_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = Fake {
            entry: None,
            broken: false,
        };
        let real = file(dir.path(), "real", "secret-value", 0o600);
        let link = dir.path().join("link");
        symlink(&real, &link).unwrap();
        let said = run(&store, None, Some(&link)).unwrap_err();
        assert!(said.contains("symbolic link"), "{said}");

        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        let said = run(&store, None, Some(&sub)).unwrap_err();
        assert!(said.contains("directory"), "{said}");

        // Another user: the same file, seen by a process whose uid differs.
        let key = CredentialKey::orchestrator("runtime/x@u");
        let owner = std::fs::metadata(&real).unwrap().uid();
        let other = || Some(owner + 1);
        let chain = Chain {
            store: &store,
            key: &key,
            credentials_dir: None,
            token_file: Some(&real),
            current_uid: &other,
        };
        let said = resolve(&chain, "x").unwrap_err();
        assert!(said.contains("owned by user"), "{said}");
        assert!(!said.contains("secret-value"));
    }

    #[test]
    fn only_the_trailing_newline_is_trimmed_and_an_empty_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let store = Fake {
            entry: None,
            broken: false,
        };
        let token = file(dir.path(), "t", " pad \ttok \r\n", 0o600);
        assert_eq!(run(&store, None, Some(&token)).unwrap().0, " pad \ttok ");
        let empty = file(dir.path(), "e", "\n", 0o600);
        assert!(
            run(&store, None, Some(&empty))
                .unwrap_err()
                .contains("empty")
        );
    }

    fn key_run(
        store: &Fake,
        credentials_dir: Option<PathBuf>,
        key_file: Option<&Path>,
    ) -> Result<Option<(String, Source)>, String> {
        let key = CredentialKey::orchestrator("runtime-key/x@u");
        let probe = tempfile::tempdir().unwrap();
        let uid = std::fs::metadata(probe.path()).unwrap().uid();
        let me = move || Some(uid);
        let chain = Chain {
            store,
            key: &key,
            credentials_dir,
            token_file: key_file,
            current_uid: &me,
        };
        resolve_key(&chain)
            .map(|found| found.map(|(secret, source)| (secret.expose().to_owned(), source)))
    }

    #[test]
    fn the_runtime_key_follows_the_same_chain_and_is_none_when_nothing_has_one() {
        let dir = tempfile::tempdir().unwrap();
        let file_key = file(dir.path(), "k", "from-file", 0o600);
        file(dir.path(), KEY_CREDENTIAL_NAME, "from-systemd", 0o400);
        let store = |entry, broken| Fake { entry, broken };
        let all = key_run(
            &store(Some("kc"), false),
            Some(dir.path().into()),
            Some(&file_key),
        );
        assert_eq!(all.unwrap(), Some(("kc".to_owned(), Source::Keychain)));
        let credential = key_run(
            &store(None, false),
            Some(dir.path().into()),
            Some(&file_key),
        );
        assert_eq!(
            credential.unwrap(),
            Some(("from-systemd".to_owned(), Source::SystemdCredential))
        );
        let file_only = key_run(&store(None, false), None, Some(&file_key));
        assert_eq!(
            file_only.unwrap(),
            Some(("from-file".to_owned(), Source::TokenFile))
        );
        assert_eq!(key_run(&store(None, false), None, None).unwrap(), None);
        // A keychain that cannot be read, with nothing else: an error, not "no key".
        let broken = key_run(&store(None, true), None, None).unwrap_err();
        assert!(broken.contains("runtime key"), "{broken}");
        // A key file others can read is refused like a token file.
        let open = file(dir.path(), "open", "x", 0o644);
        assert!(key_run(&store(None, false), None, Some(&open)).is_err());
    }
}
