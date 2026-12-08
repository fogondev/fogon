//! `fogon doctor`: loads `factory.yaml`, wires the Multica adapter and the read-only state into
//! the `run_doctor` use case and prints the report.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use fogon_core::factory::application::{
    CheckStatus, CredentialStore, DoctorReport, DoctorState, HostTarget, OrchestratorAccess,
    StateStore, run_doctor, sync_scope,
};
use fogon_sqlite::{SqliteStateStore, resolve_state_path};

use crate::doctor_host::{self, HostArgs};
use crate::sync::Setup;
use crate::{config, say};

/// Runs the command with the given streams; returns the exit code.
/// What the evidence shows when requests go through `FOGON_MULTICA_SOCKET`, nothing otherwise.
fn transport_note(orchestrator: &fogon_multica::MulticaOrchestrator) -> &'static str {
    if orchestrator.over_unix_socket() {
        " (via unix socket)"
    } else {
        ""
    }
}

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
    // With `--host` the orchestrator is optional: variables that are not set do not stop the load.
    let loaded = if host.is_some() {
        config::load_for_host(err, path, env)
    } else {
        config::load(err, path, env).map(|factory| (factory, Vec::new()))
    };
    let Some((factory, unset)) = loaded else {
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
    let attempt = if !unset.is_empty() {
        // Nothing is built or read: the placeholders never leave this process.
        let verb = if unset.len() == 1 { "is" } else { "are" };
        config::Attempt::Skip(format!("{} {verb} not set", unset.join(", ")))
    } else if host.is_some() {
        config::connect_or_skip(err, path, &factory, store)
    } else {
        match config::connect(err, path, &factory, Some(store)) {
            Some(connection) => config::Attempt::Connected(Box::new(connection)),
            None => config::Attempt::Failed,
        }
    };
    let connection = match attempt {
        config::Attempt::Failed => return ExitCode::FAILURE,
        config::Attempt::Skip(reason) => {
            return skipped((out, store), err, &factory, host.as_ref(), &reason);
        }
        config::Attempt::Connected(connection) => connection,
    };
    let orchestrator = connection.orchestrator;
    // The file chooses where the token goes: show the destination before any request.
    say(
        out,
        &format!(
            "orchestrator: {}{} (from {})",
            orchestrator.destination(),
            transport_note(&orchestrator),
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
        run_doctor(
            OrchestratorAccess::Connect(&orchestrator),
            &factory,
            &doctor_state,
            host_target(host.as_ref()).as_ref(),
        )
        .await
    });
    print_report(out, &report, store);
    exit_code(&report)
}

fn host_target(host: Option<&doctor_host::Host>) -> Option<HostTarget<'_>> {
    host.map(|host| HostTarget {
        runtime: &host.runtime,
        dir: &host.dir,
        provider: &host.adapter,
    })
}

/// The report of a run whose orchestrator check is skipped: no request, no state, no
/// `orchestrator:` line; only the host checks run.
fn skipped(
    (out, store): (&mut dyn Write, &dyn CredentialStore),
    err: &mut dyn Write,
    factory: &fogon_core::factory::domain::Factory,
    host: Option<&doctor_host::Host>,
    reason: &str,
) -> ExitCode {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    let reason = format!("{reason} (not needed for the host checks)");
    let report = runtime.block_on(run_doctor(
        OrchestratorAccess::Skip(&reason),
        factory,
        &DoctorState::Missing,
        host_target(host).as_ref(),
    ));
    print_report(out, &report, store);
    exit_code(&report)
}

fn exit_code(report: &DoctorReport) -> ExitCode {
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

fn print_report(out: &mut dyn Write, report: &DoctorReport, store: &dyn CredentialStore) {
    for check in &report.checks {
        let line = match &check.status {
            CheckStatus::Passed(detail) => format!("ok   {}: {detail}", check.name),
            CheckStatus::Failed(reason) => format!("FAIL {}: {reason}", check.name),
            CheckStatus::Skipped(reason) => format!("skip {}: {reason}", check.name),
        };
        say(out, &line);
    }
    for note in &report.notes {
        say(out, note);
    }
    // Warnings only: evals are optional, so these lines never change the exit status.
    for line in crate::eval_setup::doctor_lines(store) {
        say(out, &line);
    }
}
