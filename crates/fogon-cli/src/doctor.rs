//! `fogon doctor`: loads `factory.yaml`, wires the Multica adapter and the read-only state into
//! the `run_doctor` use case and prints the report.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use fogon_core::factory::application::{
    CheckStatus, DoctorReport, DoctorState, HostTarget, StateStore, run_doctor, sync_scope,
};
use fogon_sqlite::{SqliteStateStore, resolve_state_path};

use crate::doctor_host::{self, HostArgs};
use crate::sync::Setup;
use crate::{config, say};

/// Runs the command with the given streams; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    setup: Setup<'_>,
    host: Option<HostArgs>,
) -> ExitCode {
    let Setup {
        config: path,
        state,
        env,
        store,
    } = setup;
    let Some(factory) = config::load(err, path, env) else {
        return ExitCode::FAILURE;
    };
    // A usage error comes before any request and any process.
    let host = match host {
        None => None,
        Some(args) => {
            let home = std::env::var("HOME").ok();
            let search_path = std::env::var_os("PATH").unwrap_or_default();
            match doctor_host::resolve(err, args, &factory, home.as_deref(), search_path) {
                Some(host) => Some(host),
                None => return ExitCode::from(2),
            }
        }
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
    let report = runtime.block_on(async {
        let doctor_state = read_state(
            state,
            &orchestrator.destination(),
            factory.orchestrator().workspace(),
        )
        .await;
        let target = host.as_ref().map(|host| HostTarget {
            runtime: &host.runtime,
            dir: &host.dir,
            provider: &host.adapter,
        });
        run_doctor(&orchestrator, &factory, &doctor_state, target.as_ref()).await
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
