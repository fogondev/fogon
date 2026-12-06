//! `fogon doctor`: loads `factory.yaml`, wires the Multica adapter into the `run_doctor` use case
//! and prints the report.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use fogon_core::factory::application::{
    CheckStatus, CredentialStore, DoctorReport, Environment, run_doctor,
};

use crate::{config, say};

/// Runs the command with the given streams; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    path: &Path,
    env: &dyn Environment,
    store: &dyn CredentialStore,
) -> ExitCode {
    let Some(factory) = config::load(err, path, env) else {
        return ExitCode::FAILURE;
    };
    let Some(connection) = config::connect(err, path, &factory, Some(store)) else {
        return ExitCode::FAILURE;
    };
    let orchestrator = connection.orchestrator;
    // The file chooses where the token goes: show the destination before any request.
    say(
        out,
        &format!(
            "orchestrator: {} (from {})",
            orchestrator.destination(),
            path.display()
        ),
    );
    if let Some(origin) = &connection.origin {
        say(out, &format!("credentials: {}", origin.describe()));
    }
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

fn print_report(out: &mut dyn Write, report: &DoctorReport) {
    for check in &report.checks {
        let line = match &check.status {
            CheckStatus::Passed(detail) => format!("ok   {}: {detail}", check.name),
            CheckStatus::Failed(reason) => format!("FAIL {}: {reason}", check.name),
        };
        say(out, &line);
    }
}
