//! `fogon doctor`: loads `factory.yaml`, wires the Multica adapter into the `run_doctor` use case
//! and prints the report.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use fogon_core::factory::application::{
    CheckStatus, DoctorReport, Environment, LoadFactoryError, load_factory, run_doctor,
};
use fogon_multica::{ConfigError, MulticaOrchestrator};
use fogon_yaml::YamlFactoryFile;

use crate::say;

/// Runs the command with the given streams; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    config: &Path,
    env: &dyn Environment,
) -> ExitCode {
    let file = config.display().to_string();
    let factory = match load_factory(&YamlFactoryFile::new(config), env) {
        Ok(factory) => factory,
        Err(LoadFactoryError::Source(error)) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
        Err(LoadFactoryError::Invalid(issues)) => {
            for issue in issues {
                say(err, &format!("error: {file}: {issue}"));
            }
            return ExitCode::FAILURE;
        }
    };
    let settings = factory.orchestrator();
    let orchestrator = match MulticaOrchestrator::new(
        settings.url(),
        settings.token().expose(),
        settings.workspace(),
    ) {
        Ok(orchestrator) => orchestrator,
        Err(error) => {
            say(err, &format!("error: {file}: {}", describe(&error)));
            return ExitCode::FAILURE;
        }
    };
    // The file chooses where the token goes: show the destination before any request.
    say(
        out,
        &format!("orchestrator: {} (from {file})", orchestrator.destination()),
    );
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    let report = runtime.block_on(run_doctor(&orchestrator));
    print_report(out, &report);
    if report.is_healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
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

fn print_report(out: &mut dyn Write, report: &DoctorReport) {
    for check in &report.checks {
        let line = match &check.status {
            CheckStatus::Passed(detail) => format!("ok   {}: {detail}", check.name),
            CheckStatus::Failed(reason) => format!("FAIL {}: {reason}", check.name),
        };
        say(out, &line);
    }
}
