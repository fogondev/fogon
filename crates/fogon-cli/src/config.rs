//! Loading `factory.yaml` and building the Multica adapter, shared by the commands.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{
    CredentialKey, CredentialStore, Environment, FactorySourceError, LoadFactoryError, TokenError,
    TokenOrigin, load_factory, load_factory_with_folders, resolve_token,
};
use fogon_core::factory::domain::{Factory, TokenSource};
use fogon_core::shared::domain::Secret;
use fogon_multica::{ConfigError, MulticaOrchestrator, destination_of, normalize_base_url};
use fogon_yaml::{DiskFolders, YamlFactoryFile};

use crate::say;

/// The file name looked for in the current directory.
const DEFAULT_FILE: &str = "factory.yaml";

/// Where `factory.yaml` is: `--config` when given, else `./factory.yaml` when it exists, else
/// `~/.fogon/factory.yaml` when it exists, else `./factory.yaml` (which then is "not found").
pub(crate) fn locate(explicit: Option<PathBuf>, home: Option<&Path>) -> PathBuf {
    if let Some(path) = explicit {
        return path;
    }
    let local = PathBuf::from(DEFAULT_FILE);
    if local.exists() {
        return local;
    }
    home.map(machine_file)
        .filter(|path| path.exists())
        .unwrap_or(local)
}

/// `~/.fogon/factory.yaml`.
fn machine_file(home: &Path) -> PathBuf {
    home.join(".fogon").join(DEFAULT_FILE)
}

/// The environment of a command that does not need the token: a missing variable with TOKEN in
/// its name gets a placeholder that is never sent anywhere.
pub(crate) struct WithoutToken<'a>(pub(crate) &'a dyn Environment);

impl Environment for WithoutToken<'_> {
    fn var(&self, name: &str) -> Option<String> {
        self.0
            .var(name)
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                name.to_ascii_uppercase()
                    .contains("TOKEN")
                    .then(|| "not-used".to_owned())
            })
    }
}

/// An environment that remembers which variables the file asked for and the process does not have
/// (unset or blank). Only the loader asks, and only for names of the `MULTICA_*` and `FOGON_*`
/// namespaces, so a recorded name is safe to print; a value is never kept.
///
/// With placeholders, an unset variable is answered with a dummy value so the file still loads:
/// only for a run that never sends it anywhere.
pub(crate) struct Recording<'a> {
    inner: &'a dyn Environment,
    placeholders: bool,
    unset: RefCell<Vec<String>>,
}

impl<'a> Recording<'a> {
    /// Records and answers like `inner`.
    pub(crate) fn new(inner: &'a dyn Environment) -> Self {
        Self {
            inner,
            placeholders: false,
            unset: RefCell::default(),
        }
    }

    /// Records, and answers an unset variable with a placeholder.
    pub(crate) fn with_placeholders(inner: &'a dyn Environment) -> Self {
        Self {
            placeholders: true,
            ..Self::new(inner)
        }
    }

    /// The unset variables asked for so far, in the order asked, each once.
    pub(crate) fn unset(&self) -> Vec<String> {
        self.unset.borrow().clone()
    }
}

impl Environment for Recording<'_> {
    fn var(&self, name: &str) -> Option<String> {
        if let Some(value) = self.inner.var(name).filter(|v| !v.trim().is_empty()) {
            return Some(value);
        }
        let mut unset = self.unset.borrow_mut();
        if !unset.iter().any(|known| known == name) {
            unset.push(name.to_owned());
        }
        self.placeholders.then(|| "not-used".to_owned())
    }
}

/// Why the file did not load, as the lines to print (no `error:` prefix).
pub(crate) enum Failure {
    /// The file could not be read or parsed.
    Source(String),
    /// The file was read and has these problems, as `<field>: <message>`.
    Issues(Vec<String>),
}

/// Loads and validates the file, saying nothing.
pub(crate) fn try_load(config: &Path, env: &dyn Environment) -> Result<Factory, Failure> {
    try_load_with_warnings(config, env).map(|(factory, _)| factory)
}

/// Like [`try_load`], with the projects of the folders opened on this machine (D94) and the lines
/// that tell which of them were skipped.
pub(crate) fn try_load_with_warnings(
    config: &Path,
    env: &dyn Environment,
) -> Result<(Factory, Vec<String>), Failure> {
    let source = YamlFactoryFile::new(config);
    let loaded = match DiskFolders::beside(config, 0) {
        Some(folders) => load_factory_with_folders(&source, &folders, env)
            .map(|loaded| (loaded.factory, loaded.warnings)),
        None => load_factory(&source, env).map(|factory| (factory, Vec::new())),
    };
    loaded.map_err(|error| match error {
        LoadFactoryError::Source(error) => Failure::Source(describe_source(config, &error)),
        LoadFactoryError::Invalid(issues) => {
            Failure::Issues(issues.iter().map(ToString::to_string).collect())
        }
    })
}

fn print_failure(err: &mut dyn Write, config: &Path, failure: &Failure) {
    match failure {
        Failure::Source(text) => say(err, &format!("error: {text}")),
        Failure::Issues(lines) => {
            let file = config.display();
            for line in lines {
                say(err, &format!("error: {file}: {line}"));
            }
        }
    }
}

/// Loads and validates the file; prints every problem to `err` and returns `None` on failure.
///
/// When a variable the file names is not set, it also says how to keep the token in the keychain
/// instead.
pub(crate) fn load(err: &mut dyn Write, config: &Path, env: &dyn Environment) -> Option<Factory> {
    let recording = Recording::new(env);
    match try_load_with_warnings(config, &recording) {
        Ok((factory, warnings)) => {
            for warning in warnings {
                say(err, &format!("warning: {warning}"));
            }
            Some(factory)
        }
        Err(failure) => {
            print_failure(err, config, &failure);
            if !recording.unset().is_empty() {
                say(
                    err,
                    &format!(
                        "hint: set those variables, or keep the token in the keychain instead: remove the `token:` line from {},\n  write `url:` and `workspace:` as plain values, and run `fogon login`.",
                        config.display()
                    ),
                );
            }
            None
        }
    }
}

/// Like [`load`] for a run that does not need the orchestrator (`doctor --host`): a variable that
/// is not set does not fail the load. Returns the factory and the names of the unset variables.
pub(crate) fn load_for_host(
    err: &mut dyn Write,
    config: &Path,
    env: &dyn Environment,
) -> Option<(Factory, Vec<String>)> {
    let recording = Recording::with_placeholders(env);
    match try_load(config, &recording) {
        Ok(factory) => Some((factory, recording.unset())),
        Err(failure) => {
            print_failure(err, config, &failure);
            None
        }
    }
}

/// The message of a source error; the default location also names the machine-wide file.
fn describe_source(config: &Path, error: &FactorySourceError) -> String {
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match (error, home) {
        (FactorySourceError::NotFound { location }, Some(home))
            if config == Path::new(DEFAULT_FILE) =>
        {
            format!(
                "{location} not found, nor {} (pass --config <path>, or copy factory.example.yaml)",
                machine_file(&home).display()
            )
        }
        _ => error.to_string(),
    }
}

/// What `login` finds in the file: its orchestrator URL and workspace, without needing its token.
pub(crate) enum OrchestratorFile {
    /// There is no file.
    Absent,
    /// The file loads: URL, workspace and where its token comes from.
    Loaded(String, String, TokenSource),
    /// The file exists and does not load: the problems, as lines.
    Unloadable(Vec<String>),
}

/// Reads the file's orchestrator section, printing nothing.
pub(crate) fn orchestrator_of(config: &Path, env: &dyn Environment) -> OrchestratorFile {
    if !config.exists() {
        return OrchestratorFile::Absent;
    }
    match try_load(config, &WithoutToken(env)) {
        Ok(factory) => {
            let settings = factory.orchestrator();
            OrchestratorFile::Loaded(
                settings.url().to_owned(),
                settings.workspace().to_owned(),
                settings.token().clone(),
            )
        }
        Err(Failure::Source(text)) => OrchestratorFile::Unloadable(vec![text]),
        Err(Failure::Issues(lines)) => OrchestratorFile::Unloadable(lines),
    }
}

/// The adapter for the file's orchestrator and where its token came from.
pub(crate) struct Connection {
    pub(crate) orchestrator: MulticaOrchestrator,
    /// `None` when no token was needed (`stats --no-collect`).
    pub(crate) origin: Option<TokenOrigin>,
}

/// Builds the adapter for the file's orchestrator section; prints the problem and returns `None`
/// when it is invalid or has no token. Nothing is sent.
///
/// The token is read from the keychain here (never while validating the file), and only when the
/// file does not name a variable. With `store` set to `None` the keychain is not read and a
/// placeholder stands in: only for a report that never contacts Multica.
pub(crate) fn connect(
    err: &mut dyn Write,
    config: &Path,
    factory: &Factory,
    store: Option<&dyn CredentialStore>,
) -> Option<Connection> {
    match attempt(err, config, factory, store, false) {
        Attempt::Connected(connection) => Some(*connection),
        Attempt::Skip(_) | Attempt::Failed => None,
    }
}

/// How an attempt to connect ended.
pub(crate) enum Attempt {
    /// The adapter is ready.
    Connected(Box<Connection>),
    /// No token could be had and the caller does not need one; why.
    Skip(String),
    /// A problem was printed.
    Failed,
}

/// [`connect`] for a run that can do without the orchestrator (`doctor --host`): when the keychain
/// has no token or cannot be read, that is a skip with the reason, not an error.
pub(crate) fn connect_or_skip(
    err: &mut dyn Write,
    config: &Path,
    factory: &Factory,
    store: &dyn CredentialStore,
) -> Attempt {
    attempt(err, config, factory, Some(store), true)
}

fn attempt(
    err: &mut dyn Write,
    config: &Path,
    factory: &Factory,
    store: Option<&dyn CredentialStore>,
    skippable: bool,
) -> Attempt {
    let settings = factory.orchestrator();
    let file = config.display();
    let base_url = match normalize_base_url(settings.url()) {
        Ok(url) => url,
        Err(problem) => {
            let message = describe(&ConfigError::InvalidUrl(problem));
            say(err, &format!("error: {file}: {message}"));
            return Attempt::Failed;
        }
    };
    let (secret, origin) = match (store, settings.token()) {
        (Some(store), source) => {
            let key = CredentialKey::orchestrator(&base_url);
            match resolve_token(source, &key, &destination_of(&base_url), store) {
                Ok(resolved) => (resolved.secret, Some(resolved.origin)),
                Err(error) if skippable => {
                    return Attempt::Skip(match error {
                        TokenError::Missing { host } => {
                            format!("no Multica token for {host} for this user")
                        }
                        unreadable @ TokenError::Unreadable { .. } => unreadable.to_string(),
                    });
                }
                Err(error) => {
                    say(err, &format!("error: {error}"));
                    return Attempt::Failed;
                }
            }
        }
        (None, TokenSource::Environment { secret, .. }) => (secret.clone(), None),
        (None, TokenSource::CredentialStore) => (Secret::new("not-used"), None),
    };
    match orchestrator_for(&base_url, secret.expose(), settings.workspace()) {
        Ok(orchestrator) => Attempt::Connected(Box::new(Connection {
            orchestrator,
            origin,
        })),
        Err(error) => {
            say(err, &format!("error: {file}: {}", describe(&error)));
            Attempt::Failed
        }
    }
}

/// The environment variable that points `fogon` at a Multica emulator's Unix socket. Only
/// `fogon qa run` sets it (FOGO-140, ADR 0016); the adapter accepts it for a plain http loopback
/// URL and for nothing else.
pub(crate) const SOCKET_VARIABLE: &str = "FOGON_MULTICA_SOCKET";

/// The adapter for `base_url`: over the Unix socket named by [`SOCKET_VARIABLE`] when it is set
/// and not empty, over the network otherwise.
pub(crate) fn orchestrator_for(
    base_url: &str,
    token: &str,
    workspace: &str,
) -> Result<MulticaOrchestrator, ConfigError> {
    match std::env::var_os(SOCKET_VARIABLE).filter(|value| !value.is_empty()) {
        Some(socket) => {
            MulticaOrchestrator::over_socket(base_url, token, workspace, Path::new(&socket))
        }
        None => MulticaOrchestrator::new(base_url, token, workspace),
    }
}

/// Maps an adapter error to a message that names the field and never shows its value.
pub(crate) fn describe(error: &ConfigError) -> String {
    match error {
        ConfigError::InvalidSocket => format!(
            "{SOCKET_VARIABLE} is not usable: it needs an absolute path and a plain http loopback orchestrator.url"
        ),
        ConfigError::InvalidUrl(problem) => format!("orchestrator.url is invalid: {problem}"),
        ConfigError::InvalidToken => "orchestrator.token is invalid: it is empty or contains characters that cannot be sent in an HTTP header".to_owned(),
        ConfigError::InvalidWorkspace => "orchestrator.workspace is invalid: it is empty or contains characters that cannot be sent in an HTTP header".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_explicit_path_always_wins() {
        let path = locate(Some(PathBuf::from("elsewhere.yaml")), Some(Path::new("/h")));
        assert_eq!(path, PathBuf::from("elsewhere.yaml"));
    }

    #[test]
    fn the_machine_file_is_used_only_when_it_exists() {
        let home = tempfile::tempdir().unwrap();
        // No file anywhere: the default name, which then reports "not found".
        assert_eq!(
            locate(None, Some(home.path())),
            PathBuf::from("factory.yaml")
        );
        std::fs::create_dir(home.path().join(".fogon")).unwrap();
        std::fs::write(home.path().join(".fogon/factory.yaml"), "x").unwrap();
        assert_eq!(
            locate(None, Some(home.path())),
            home.path().join(".fogon/factory.yaml")
        );
    }
}
