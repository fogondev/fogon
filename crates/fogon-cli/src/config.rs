//! Loading `factory.yaml` and building the Multica adapter, shared by the commands.

use std::io::Write;
use std::path::Path;

use fogon_core::factory::application::{Environment, LoadFactoryError, load_factory};
use fogon_core::factory::domain::Factory;
use fogon_multica::{ConfigError, MulticaOrchestrator};
use fogon_yaml::YamlFactoryFile;

use crate::say;

/// Loads and validates the file; prints every problem to `err` and returns `None` on failure.
pub(crate) fn load(err: &mut dyn Write, config: &Path, env: &dyn Environment) -> Option<Factory> {
    let file = config.display().to_string();
    match load_factory(&YamlFactoryFile::new(config), env) {
        Ok(factory) => Some(factory),
        Err(LoadFactoryError::Source(error)) => {
            say(err, &format!("error: {error}"));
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

/// Builds the adapter for the file's orchestrator section; prints the problem and returns `None`
/// when it is invalid. Nothing is sent.
pub(crate) fn connect(
    err: &mut dyn Write,
    config: &Path,
    factory: &Factory,
) -> Option<MulticaOrchestrator> {
    let settings = factory.orchestrator();
    match MulticaOrchestrator::new(
        settings.url(),
        settings.token().expose(),
        settings.workspace(),
    ) {
        Ok(orchestrator) => Some(orchestrator),
        Err(error) => {
            let file = config.display();
            say(err, &format!("error: {file}: {}", describe(&error)));
            None
        }
    }
}

/// Maps an adapter error to a message that names the field and never shows its value.
fn describe(error: &ConfigError) -> String {
    match error {
        ConfigError::InvalidUrl(problem) => format!("orchestrator.url is invalid: {problem}"),
        ConfigError::InvalidToken => "orchestrator.token is invalid: it is empty or contains characters that cannot be sent in an HTTP header".to_owned(),
        ConfigError::InvalidWorkspace => "orchestrator.workspace is invalid: it is empty or contains characters that cannot be sent in an HTTP header".to_owned(),
    }
}
