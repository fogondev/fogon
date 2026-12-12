//! `fogon sync`: applies `factory.yaml` to the orchestrator (D134), the local one or a remote one,
//! and prints the plan, its fingerprint and what was done.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_app::open_local_config;
use fogon_core::factory::application::{
    Clock, CredentialStore, DeclarativeTarget, Environment, SyncContext, SyncError, apply_sync,
    plan_sync,
};
use fogon_core::factory::domain::{Factory, OrchestratorMode, Timestamp};
use fogon_sqlite::resolve_state_path;

use crate::{config, say};

/// What the user asked for; arguments are already validated.
pub(crate) enum Action {
    /// `fogon sync`.
    Plan,
    /// `fogon sync --apply`.
    Apply { fingerprint: String },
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

/// The state database of the local orchestrator, as `fogond` resolves it: `--state`, else
/// `$FOGON_STATE_PATH`, else `~/.fogon/state.db`.
pub(crate) fn local_state_path(state: Option<PathBuf>) -> Result<PathBuf, String> {
    resolve_state_path(
        state,
        std::env::var_os("FOGON_STATE_PATH"),
        std::env::var_os("HOME").map(PathBuf::from),
    )
    .map_err(|error| error.to_string())
}

/// Runs the command; returns the exit code.
pub(crate) fn run(
    out: &mut dyn Write,
    err: &mut dyn Write,
    setup: Setup<'_>,
    action: &Action,
) -> ExitCode {
    let Some(factory) = config::load(err, setup.config, setup.env) else {
        return ExitCode::FAILURE;
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    match factory.orchestrator().mode() {
        OrchestratorMode::Local => {
            let path = match local_state_path(setup.state) {
                Ok(path) => path,
                Err(error) => {
                    say(err, &format!("error: {error}"));
                    return ExitCode::FAILURE;
                }
            };
            runtime.block_on(async {
                let target = match open_local_config(&path).await {
                    Ok(target) => target,
                    Err(error) => {
                        say(err, &format!("error: {error}"));
                        return ExitCode::FAILURE;
                    }
                };
                // Local mode contacts nobody: say where the projects go.
                say(
                    out,
                    &format!("applying to this machine ({})", path.display()),
                );
                execute(
                    (out, err),
                    &factory,
                    &target.sync_target(),
                    "this machine",
                    action,
                )
                .await
            })
        }
        OrchestratorMode::Remote => {
            // `load` validated that a remote orchestrator has its URL.
            let url = factory.orchestrator().url().unwrap_or_default();
            let Some(remote) = config::connect(err, url, setup.env, setup.store) else {
                return ExitCode::FAILURE;
            };
            // The file chooses where the token goes: show the destination before any request.
            say(out, &format!("contacting {}", remote.destination));
            runtime.block_on(execute(
                (out, err),
                &factory,
                &remote.client,
                &remote.destination,
                action,
            ))
        }
    }
}

async fn execute(
    (out, err): (&mut dyn Write, &mut dyn Write),
    factory: &Factory,
    target: &dyn DeclarativeTarget,
    destination: &str,
    action: &Action,
) -> ExitCode {
    let ctx = SyncContext {
        factory,
        target,
        destination,
        skills: &fogon_yaml::EmbeddedSkillPack,
    };
    match action {
        Action::Plan => match plan_sync(&ctx).await {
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
        Action::Apply { fingerprint } => match apply_sync(&ctx, fingerprint).await {
            Ok(report) => {
                say(out, report.render().trim_end());
                match &report.failure {
                    Some(error) => fail(err, error),
                    None => ExitCode::SUCCESS,
                }
            }
            Err(error) => fail(err, &error),
        },
    }
}

fn fail(err: &mut dyn Write, error: &SyncError) -> ExitCode {
    say(err, &format!("error: {error}"));
    ExitCode::FAILURE
}
