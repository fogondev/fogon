//! `fogon doctor`: wires the Multica adapter into the `run_doctor` use case and prints the report.

use std::io::Write;
use std::process::ExitCode;

use fogon_core::factory::application::{CheckStatus, DoctorReport, run_doctor};
use fogon_multica::{ConfigError, MulticaOrchestrator};

use crate::say;
use crate::settings::{self, Settings};

/// Runs the command with the given streams and environment; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    env: impl Fn(&str) -> Option<String>,
) -> ExitCode {
    let settings = match Settings::from_env(env) {
        Ok(settings) => settings,
        Err(missing) => {
            say(
                err,
                &format!(
                    "error: missing environment variables: {}",
                    missing.join(", ")
                ),
            );
            return ExitCode::FAILURE;
        }
    };
    let orchestrator =
        match MulticaOrchestrator::new(&settings.url, &settings.token, &settings.workspace) {
            Ok(orchestrator) => orchestrator,
            Err(error) => {
                say(err, &format!("error: {}", describe(&error)));
                return ExitCode::FAILURE;
            }
        };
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

/// Maps an adapter error to a message that names the variable and never shows its value.
fn describe(error: &ConfigError) -> String {
    match error {
        ConfigError::InvalidUrl(problem) => format!("{} is invalid: {problem}", settings::URL),
        ConfigError::InvalidToken => format!(
            "{} is invalid: it is empty or contains characters that cannot be sent in an HTTP header",
            settings::TOKEN
        ),
        ConfigError::InvalidWorkspace => format!(
            "{} is invalid: it is empty or contains characters that cannot be sent in an HTTP header",
            settings::WORKSPACE
        ),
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
