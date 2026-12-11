//! Loading `factory.yaml` and reaching the orchestrator it names, shared by the commands.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{
    CredentialKey, CredentialStore, Environment, FactorySourceError, LoadFactoryError, TokenError,
    TokenOrigin, load_factory, load_factory_with_folders, resolve_token,
};
use fogon_core::factory::domain::{Factory, OrchestratorMode};
use fogon_core::shared::domain::Secret;
use fogon_orchestrator_client::{UserClient, normalize_base_url};
use fogon_yaml::{DiskFolders, YamlFactoryFile};

use crate::say;

/// The file name looked for in the current directory.
const DEFAULT_FILE: &str = "factory.yaml";

/// The variable that carries the token of a remote orchestrator instead of the keychain.
pub(crate) use fogon_core::factory::application::TOKEN_VARIABLE;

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

/// An environment that remembers which variables the file asked for and the process does not have
/// (unset or blank). Only the loader asks, and only for names of the `FOGON_*` namespace, so a
/// recorded name is safe to print; a value is never kept.
pub(crate) struct Recording<'a> {
    inner: &'a dyn Environment,
    unset: RefCell<Vec<String>>,
}

impl<'a> Recording<'a> {
    /// Records and answers like `inner`.
    pub(crate) fn new(inner: &'a dyn Environment) -> Self {
        Self {
            inner,
            unset: RefCell::default(),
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
        None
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
/// When a variable the file names is not set, it also says so.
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
            let unset = recording.unset();
            if !unset.is_empty() {
                say(
                    err,
                    &format!(
                        "hint: {} not set in the environment; or write the value in {}",
                        unset.join(", "),
                        config.display()
                    ),
                );
            }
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
                "{location} not found, nor {} (pass --config <path>, run 'fogon init', or copy factory.example.yaml)",
                machine_file(&home).display()
            )
        }
        _ => error.to_string(),
    }
}

/// What `login` finds in the file: whether it names a remote orchestrator and its URL.
pub(crate) enum OrchestratorFile {
    /// There is no file.
    Absent,
    /// The file loads: its orchestrator mode and, when remote, the URL.
    Loaded(OrchestratorMode, Option<String>),
    /// The file exists and does not load: the problems, as lines.
    Unloadable(Vec<String>),
}

/// Reads the file's orchestrator section, printing nothing.
pub(crate) fn orchestrator_of(config: &Path, env: &dyn Environment) -> OrchestratorFile {
    if !config.exists() {
        return OrchestratorFile::Absent;
    }
    match try_load(config, env) {
        Ok(factory) => {
            let settings = factory.orchestrator();
            OrchestratorFile::Loaded(settings.mode(), settings.url().map(str::to_owned))
        }
        Err(Failure::Source(text)) => OrchestratorFile::Unloadable(vec![text]),
        Err(Failure::Issues(lines)) => OrchestratorFile::Unloadable(lines),
    }
}

/// The host (and port) of a normalized base URL, to say where a token is about to go.
pub(crate) fn destination_of(base_url: &str) -> String {
    base_url
        .strip_prefix("https://")
        .or_else(|| base_url.strip_prefix("http://"))
        .unwrap_or(base_url)
        .to_owned()
}

/// A remote orchestrator, reachable with the user's token.
pub(crate) struct Remote {
    /// The client.
    pub(crate) client: UserClient,
    /// Where it is: `host[:port]`.
    pub(crate) destination: String,
    /// Where the token came from.
    pub(crate) origin: TokenOrigin,
}

/// Builds the user client of the remote orchestrator at `url`; prints the problem and returns
/// `None` when the URL is invalid or there is no token. Nothing is sent.
///
/// The token is `FOGON_ORCHESTRATOR_TOKEN` when set, else the keychain entry of that URL.
pub(crate) fn connect(
    err: &mut dyn Write,
    url: &str,
    env: &dyn Environment,
    store: &dyn CredentialStore,
) -> Option<Remote> {
    let base_url = match normalize_base_url(url) {
        Ok(base_url) => base_url,
        Err(problem) => {
            say(
                err,
                &format!("error: orchestrator.url is invalid: {problem}"),
            );
            return None;
        }
    };
    let destination = destination_of(&base_url);
    let from_environment = env
        .var(TOKEN_VARIABLE)
        .filter(|value| !value.trim().is_empty())
        .map(Secret::new);
    let key = CredentialKey::orchestrator(&base_url);
    let resolved = match resolve_token(from_environment, &key, &destination, store) {
        Ok(resolved) => resolved,
        Err(error @ (TokenError::Missing { .. } | TokenError::Unreadable { .. })) => {
            say(err, &format!("error: {error}"));
            return None;
        }
    };
    match UserClient::new(&base_url, resolved.secret.expose()) {
        Ok(client) => Some(Remote {
            client,
            destination,
            origin: resolved.origin,
        }),
        Err(error) => {
            say(
                err,
                &format!("error: orchestrator token is not usable: {error}"),
            );
            None
        }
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

    #[test]
    fn the_destination_is_the_host_without_the_scheme() {
        assert_eq!(destination_of("https://o.example.com"), "o.example.com");
        assert_eq!(destination_of("http://127.0.0.1:7410"), "127.0.0.1:7410");
    }
}
