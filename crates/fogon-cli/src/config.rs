//! Loading `factory.yaml` and building the Multica adapter, shared by the commands.

use std::io::Write;
use std::path::{Path, PathBuf};

use fogon_core::factory::application::{
    CredentialKey, CredentialStore, Environment, FactorySourceError, LoadFactoryError, TokenOrigin,
    load_factory, resolve_token,
};
use fogon_core::factory::domain::{Factory, TokenSource};
use fogon_core::shared::domain::Secret;
use fogon_multica::{ConfigError, MulticaOrchestrator, destination_of, normalize_base_url};
use fogon_yaml::YamlFactoryFile;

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

/// Loads and validates the file; prints every problem to `err` and returns `None` on failure.
pub(crate) fn load(err: &mut dyn Write, config: &Path, env: &dyn Environment) -> Option<Factory> {
    let file = config.display().to_string();
    match load_factory(&YamlFactoryFile::new(config), env) {
        Ok(factory) => Some(factory),
        Err(LoadFactoryError::Source(error)) => {
            say(err, &format!("error: {}", describe_source(config, &error)));
            None
        }
        Err(LoadFactoryError::Invalid(issues)) => {
            for issue in issues {
                say(err, &format!("error: {file}: {issue}"));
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
                "{location} not found, nor {} (pass --config <path>, or copy factory.example.yaml)",
                machine_file(&home).display()
            )
        }
        _ => error.to_string(),
    }
}

/// The file's orchestrator URL and workspace when it exists and resolves, without printing
/// anything and without needing its token.
pub(crate) fn orchestrator_of(
    config: &Path,
    env: &dyn Environment,
) -> Option<(String, String, TokenSource)> {
    if !config.exists() {
        return None;
    }
    let factory = load(&mut std::io::sink(), config, &WithoutToken(env))?;
    let settings = factory.orchestrator();
    Some((
        settings.url().to_owned(),
        settings.workspace().to_owned(),
        settings.token().clone(),
    ))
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
    let settings = factory.orchestrator();
    let file = config.display();
    let base_url = match normalize_base_url(settings.url()) {
        Ok(url) => url,
        Err(problem) => {
            let message = describe(&ConfigError::InvalidUrl(problem));
            say(err, &format!("error: {file}: {message}"));
            return None;
        }
    };
    let (secret, origin) = match (store, settings.token()) {
        (Some(store), source) => {
            let key = CredentialKey::orchestrator(&base_url);
            match resolve_token(source, &key, &destination_of(&base_url), store) {
                Ok(resolved) => (resolved.secret, Some(resolved.origin)),
                Err(error) => {
                    say(err, &format!("error: {error}"));
                    return None;
                }
            }
        }
        (None, TokenSource::Environment { secret, .. }) => (secret.clone(), None),
        (None, TokenSource::CredentialStore) => (Secret::new("not-used"), None),
    };
    match MulticaOrchestrator::new(&base_url, secret.expose(), settings.workspace()) {
        Ok(orchestrator) => Some(Connection {
            orchestrator,
            origin,
        }),
        Err(error) => {
            say(err, &format!("error: {file}: {}", describe(&error)));
            None
        }
    }
}

/// Maps an adapter error to a message that names the field and never shows its value.
pub(crate) fn describe(error: &ConfigError) -> String {
    match error {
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
