//! `fogon doctor`: loads `factory.yaml`, wires the Multica adapter and the read-only state into
//! the `run_doctor` use case and prints the report.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use fogon_core::factory::application::{
    CheckStatus, DoctorReport, DoctorState, Environment, StateStore, run_doctor, sync_scope,
};
use fogon_sqlite::{SqliteStateStore, resolve_state_path};

use crate::{config, say};

/// Runs the command with the given streams; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    path: &Path,
    state: Option<PathBuf>,
    env: &dyn Environment,
) -> ExitCode {
    let Some(factory) = config::load(err, path, env) else {
        return ExitCode::FAILURE;
    };
    let Some(orchestrator) = config::connect(err, path, &factory) else {
        return ExitCode::FAILURE;
    };
    // The file chooses where the token goes: show the destination before any request.
    say(
        out,
        &format!(
            "orchestrator: {} (from {})",
            orchestrator.destination(),
            path.display()
        ),
    );
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    let report = runtime.block_on(async {
        let doctor_state = read_state(
            state,
            &orchestrator.destination(),
            factory.orchestrator().workspace(),
        )
        .await;
        run_doctor(&orchestrator, &factory, &doctor_state).await
    });
    print_report(out, &report);
    if report.is_healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

/// What the state says about the runtimes, read without creating or changing anything.
async fn read_state(arg: Option<PathBuf>, destination: &str, workspace: &str) -> DoctorState {
    let path = match resolve_state_path(
        arg,
        std::env::var_os("FOGON_STATE_PATH"),
        std::env::var_os("HOME").map(PathBuf::from),
    ) {
        Ok(path) => path,
        Err(error) => return DoctorState::Unreadable(error.to_string()),
    };
    let scope = match sync_scope(destination, workspace) {
        Ok(scope) => scope,
        Err(error) => return DoctorState::Unreadable(error.to_string()),
    };
    match SqliteStateStore::open_read_only(&path).await {
        Ok(None) => DoctorState::Missing,
        Ok(Some(store)) => match store.runtimes(&scope).await {
            Ok(rows) => DoctorState::Known(rows),
            Err(error) => DoctorState::Unreadable(error.to_string()),
        },
        Err(error) => DoctorState::Unreadable(error.to_string()),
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
    for note in &report.notes {
        say(out, note);
    }
}
