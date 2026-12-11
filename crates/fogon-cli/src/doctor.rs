//! `fogon doctor`: loads `factory.yaml`, gathers the facts (the orchestrator, the sandboxes of the
//! projects, the provider CLIs of the host) and prints what `run_doctor` made of them.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use async_trait::async_trait;
use fogon_core::factory::application::{
    Check, CheckStatus, DoctorInputs, DoctorReport, OrchestratorAccess, OrchestratorProbe, RuntimeFact,
    SandboxAccess, SandboxFact, run_doctor, uses_sandboxes,
};
use fogon_core::factory::domain::{Factory, LauncherKind, OrchestratorMode};
use fogon_host_runtime::{DEFAULT_TIMEOUT, HostRuntime};
use fogon_launcher::config::SandboxConfig;
use fogon_orchestrator_client::{UserClient, server_version};

use crate::sync::{Setup, local_state_path};
use crate::{config, say};

/// The probe of a remote orchestrator, over the user client.
struct RemoteProbe {
    client: UserClient,
    url: String,
}

#[async_trait]
impl OrchestratorProbe for RemoteProbe {
    async fn version(&self) -> Result<String, String> {
        let found = server_version(&self.url)
            .await
            .map_err(|error| error.to_string())?;
        // The version route needs no token: one that needs it proves the token too.
        self.client
            .check()
            .await
            .map_err(|error| error.to_string())?;
        Ok(found["version"].as_str().unwrap_or("unknown").to_owned())
    }

    async fn runtimes(&self) -> Result<Vec<RuntimeFact>, String> {
        let runtimes = self
            .client
            .runtimes()
            .await
            .map_err(|error| error.to_string())?;
        Ok(runtimes
            .into_iter()
            .map(|runtime| RuntimeFact {
                name: runtime.name,
                online: runtime.online,
                providers: runtime.providers,
            })
            .collect())
    }
}

/// Runs the command with the given streams; returns the exit code.
pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, setup: Setup<'_>) -> ExitCode {
    let Setup {
        config: path,
        state,
        env,
        store,
    } = setup;
    let Some(factory) = config::load(err, path, env) else {
        return ExitCode::FAILURE;
    };
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        say(err, "error: could not start the async runtime");
        return ExitCode::FAILURE;
    };
    let home = std::env::var_os("HOME").map(PathBuf::from);
    let report = match factory.orchestrator().mode() {
        OrchestratorMode::Local => {
            let state = match local_state_path(state) {
                Ok(path) => path,
                Err(error) => {
                    say(err, &format!("error: {error}"));
                    return ExitCode::FAILURE;
                }
            };
            say(
                out,
                &format!(
                    "orchestrator: local, inside fogond (from {})",
                    path.display()
                ),
            );
            let detail = format!("inside fogond, state {}", state.display());
            local_report(&runtime, &factory, &detail, home.as_deref())
        }
        OrchestratorMode::Remote => {
            let url = factory.orchestrator().url().unwrap_or_default();
            let Some(remote) = config::connect(err, url, env, store) else {
                return ExitCode::FAILURE;
            };
            // The file chooses where the token goes: show the destination before any request.
            say(
                out,
                &format!(
                    "orchestrator: {} (from {})",
                    remote.destination,
                    path.display()
                ),
            );
            say(out, &format!("credentials: {}", remote.origin.describe()));
            let base_url = fogon_orchestrator_client::normalize_base_url(url).unwrap_or_default();
            let probe = RemoteProbe {
                client: remote.client,
                url: base_url,
            };
            runtime.block_on(run_doctor(
                &factory,
                &DoctorInputs {
                    orchestrator: OrchestratorAccess::Connect(&probe),
                    sandboxes: SandboxAccess::Skip(
                        "a remote orchestrator's runtimes keep their own sandboxes",
                    ),
                    host: None,
                },
            ))
        }
    };
    print_report(out, &report);
    if report.is_healthy() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn local_report(
    runtime: &tokio::runtime::Runtime,
    factory: &Factory,
    detail: &str,
    home: Option<&Path>,
) -> DoctorReport {
    let (facts, skip) = if uses_sandboxes(factory) {
        match sandbox_facts(factory, home) {
            Ok(facts) => (facts, None),
            Err(reason) => (Vec::new(), Some(reason)),
        }
    } else {
        (
            Vec::new(),
            Some("the host launcher runs agents without a sandbox".to_owned()),
        )
    };
    let host = (factory.orchestrator().runtime().launcher == LauncherKind::Host).then(|| {
        let dir = home.map_or_else(|| PathBuf::from(".fogon"), |home| home.join(".fogon"));
        HostRuntime::new(
            std::env::var_os("PATH").unwrap_or_default(),
            dir,
            DEFAULT_TIMEOUT,
        )
    });
    let sandboxes = match &skip {
        Some(reason) => SandboxAccess::Skip(reason),
        None => SandboxAccess::Facts(&facts),
    };
    let mismatches = if skip.is_none() {
        sandbox_mount_mismatches(factory, home)
    } else {
        Vec::new()
    };
    let mut report = runtime.block_on(run_doctor(
        factory,
        &DoctorInputs {
            orchestrator: OrchestratorAccess::Local(detail),
            sandboxes,
            host: host
                .as_ref()
                .map(|host| host as &dyn fogon_core::factory::application::RuntimeProvider),
        },
    ));
    for mismatch in mismatches {
        report.checks.push(Check {
            name: format!("mounts of sandbox {}", mismatch.sandbox),
            status: CheckStatus::Failed(mismatch.message()),
        });
    }
    report
}

/// The sandboxes that still hold a wider mount than their project's folder.
fn sandbox_mount_mismatches(
    factory: &Factory,
    home: Option<&Path>,
) -> Vec<fogon_launcher::sandbox_facts::MountMismatch> {
    let Some(home) = home else {
        return Vec::new();
    };
    let Ok(settings) = SandboxConfig::load(&home.join(".fogon").join("sandbox.yaml"), home) else {
        return Vec::new();
    };
    let projects: Vec<String> = factory
        .projects()
        .iter()
        .map(|project| project.name.as_str().to_owned())
        .collect();
    fogon_launcher::sandbox_facts::mount_mismatches(&settings, &projects)
}

/// What `sbx` says about the sandbox of each project (the launcher crate asks; `fogond`'s doctor
/// uses the same code). `Err` (the reason) when `sbx` is not there or `sandbox.yaml` is not valid.
fn sandbox_facts(factory: &Factory, home: Option<&Path>) -> Result<Vec<SandboxFact>, String> {
    let home = home.ok_or("HOME is not set")?;
    let file = home.join(".fogon").join("sandbox.yaml");
    let settings =
        SandboxConfig::load(&file, home).map_err(|error| format!("sandbox.yaml: {error}"))?;
    let projects: Vec<String> = factory
        .projects()
        .iter()
        .map(|project| project.name.as_str().to_owned())
        .collect();
    fogon_launcher::sandbox_facts::sandbox_facts(&settings, &projects)
}

fn print_report(out: &mut dyn Write, report: &DoctorReport) {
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
}
