//! `fogon sync`, `fogon adopt` and `fogon forget`: wire the adapters into the sync use cases and
//! print what they report.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_core::factory::application::{
    AdoptTarget, Clock, CredentialStore, Environment, ForgetTarget, SyncContext, SyncError, adopt,
    apply_sync, forget, plan_sync, sync_scope,
};
use fogon_core::factory::domain::Timestamp;
use fogon_sqlite::{SqliteStateStore, resolve_state_path};
use fogon_yaml::EmbeddedBrigadePack;

use crate::{config, say};

/// What the user asked for; arguments are already validated.
pub(crate) enum Action {
    /// `fogon sync`.
    Plan,
    /// `fogon sync --apply`.
    Apply {
        fingerprint: String,
        confirm_deletes: bool,
    },
    /// `fogon adopt`.
    Adopt(AdoptTarget),
    /// `fogon forget`.
    Forget(ForgetTarget),
}

/// The system clock, as the `Clock` port.
pub(crate) struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_millis());
        Timestamp(i64::try_from(millis).unwrap_or(i64::MAX))
    }
}

/// The streams and files a command works with.
pub(crate) struct Setup<'a> {
    pub(crate) config: &'a Path,
    pub(crate) state: Option<PathBuf>,
    pub(crate) env: &'a dyn Environment,
    pub(crate) store: &'a dyn CredentialStore,
}

/// Runs the command; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    setup: Setup<'_>,
    action: Action,
) -> ExitCode {
    let Some(factory) = config::load(err, setup.config, setup.env) else {
        return ExitCode::FAILURE;
    };
    let Some(connection) = config::connect(err, setup.config, &factory, Some(setup.store)) else {
        return ExitCode::FAILURE;
    };
    let orchestrator = connection.orchestrator;
    let destination = orchestrator.destination();
    let scope = match sync_scope(&destination, factory.orchestrator().workspace()) {
        Ok(scope) => scope,
        Err(error) => {
            say(err, &format!("error: {error}"));
            return ExitCode::FAILURE;
        }
    };
    let path = match resolve_state_path(
        setup.state,
        std::env::var_os("FOGON_STATE_PATH"),
        std::env::var_os("HOME").map(PathBuf::from),
    ) {
        Ok(path) => path,
        Err(error) => {
            say(err, &format!("error: {error}"));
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
    runtime.block_on(async {
        let store = match SqliteStateStore::open(&path).await {
            Ok(store) => store,
            Err(error) => {
                say(err, &format!("error: {error}"));
                return ExitCode::FAILURE;
            }
        };
        let ctx = SyncContext {
            factory: &factory,
            pack: &EmbeddedBrigadePack,
            state: &store,
            orchestrator: &orchestrator,
            destination: &destination,
            scope: &scope,
        };
        // The file chooses where the token goes: show the destination before any request.
        if !matches!(action, Action::Forget(_)) {
            say(out, &format!("contacting {destination}"));
        }
        execute(out, err, &ctx, action).await
    })
}

async fn execute(
    out: &mut dyn Write,
    err: &mut dyn Write,
    ctx: &SyncContext<'_>,
    action: Action,
) -> ExitCode {
    match action {
        Action::Plan => match plan_sync(ctx).await {
            Ok(plan) => {
                say(out, plan.render().trim_end());
                if plan.blockers.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    ExitCode::FAILURE
                }
            }
            Err(error) => fail(err, &error),
        },
        Action::Apply {
            fingerprint,
            confirm_deletes,
        } => match apply_sync(ctx, &fingerprint, confirm_deletes, &SystemClock).await {
            Ok(report) => {
                say(out, report.render().trim_end());
                match &report.failure {
                    Some(error) => fail(err, error),
                    None => ExitCode::SUCCESS,
                }
            }
            Err(error) => fail(err, &error),
        },
        Action::Adopt(target) => finish(out, err, adopt(ctx, &target, &SystemClock).await),
        Action::Forget(target) => finish(out, err, forget(ctx, &target, &SystemClock).await),
    }
}

fn finish(out: &mut dyn Write, err: &mut dyn Write, result: Result<String, SyncError>) -> ExitCode {
    match result {
        Ok(text) => {
            say(out, &text);
            ExitCode::SUCCESS
        }
        Err(error) => fail(err, &error),
    }
}

fn fail(err: &mut dyn Write, error: &SyncError) -> ExitCode {
    say(err, &format!("error: {error}"));
    ExitCode::FAILURE
}
