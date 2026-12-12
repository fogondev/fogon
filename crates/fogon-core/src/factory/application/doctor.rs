//! `fogon doctor`: what has to be true for a task to run, as pure checks over facts the entry point
//! gathered (the orchestrator, its runtimes and the sandboxes). Reads only: nothing is
//! written and no check starts an agent.

use async_trait::async_trait;

use super::runtime_port::{ProviderState, RuntimeProvider};
use crate::factory::domain::{Factory, LauncherKind, OrchestratorMode, Provider};
use crate::shared::domain::quote;

/// Result of one `doctor` check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckStatus {
    /// The check passed, with a detail for the human (for example a version).
    Passed(String),
    /// The check failed, with the reason.
    Failed(String),
    /// The check was not run, with the reason. It is not a failure.
    Skipped(String),
}

/// One `doctor` check: what was checked and how it went.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// What was checked, in a few words.
    pub name: String,
    /// How it went.
    pub status: CheckStatus,
}

/// Everything `doctor` checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctorReport {
    /// The checks, in the order they ran.
    pub checks: Vec<Check>,
    /// Lines that are neither a pass nor a failure, printed after the checks.
    pub notes: Vec<String>,
}

impl DoctorReport {
    /// Whether no check failed (a skipped check is not a failure).
    #[must_use]
    pub fn is_healthy(&self) -> bool {
        self.checks
            .iter()
            .all(|check| !matches!(check.status, CheckStatus::Failed(_)))
    }
}

/// A runtime the orchestrator knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeFact {
    /// Its name.
    pub name: String,
    /// Whether it heartbeated lately.
    pub online: bool,
    /// The providers it runs.
    pub providers: Vec<String>,
}

/// What `doctor` asks of an orchestrator.
#[async_trait]
pub trait OrchestratorProbe: Send + Sync {
    /// The version the orchestrator reports; also proves it is reachable and the token is valid.
    async fn version(&self) -> Result<String, String>;

    /// The runtimes registered with it.
    async fn runtimes(&self) -> Result<Vec<RuntimeFact>, String>;
}

/// How `run_doctor` reaches the orchestrator.
#[derive(Clone, Copy)]
pub enum OrchestratorAccess<'a> {
    /// A remote orchestrator: connect and check it and its runtimes.
    Connect(&'a dyn OrchestratorProbe),
    /// Local mode: the orchestrator and its runtime live inside `fogond`; the text says where.
    Local(&'a str),
    /// Do not touch the orchestrator; say why in the report.
    Skip(&'a str),
}

/// One sandbox of `sbx` that carries Fogón's prefix (D149).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxFact {
    /// The sandbox of a (workspace, agent, project) pair the runtime makes on demand.
    Pair {
        /// Its name.
        name: String,
        /// Why it cannot be used (it mounts more than its project's folder); none when it can.
        problem: Option<String>,
    },
    /// An old per-project sandbox `<prefix><project>`: nothing uses it since D149.
    Legacy {
        /// Its name.
        name: String,
        /// The project its name ends with.
        project: String,
    },
}

/// What the entry point found about the sandboxes (launcher `sbx`, D82, D149).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxFacts {
    /// The template image the sandboxes start from.
    pub template: String,
    /// Whether `sbx` has it loaded.
    pub template_present: bool,
    /// The existing sandboxes with Fogón's prefix.
    pub sandboxes: Vec<SandboxFact>,
}

/// How `run_doctor` checks the sandboxes.
#[derive(Clone, Copy)]
pub enum SandboxAccess<'a> {
    /// The facts of the sandboxes.
    Facts(&'a SandboxFacts),
    /// Not checked, and why (a remote orchestrator, the host launcher, no `sbx`).
    Skip(&'a str),
}

/// What `fogon doctor` looks at.
pub struct DoctorInputs<'a> {
    /// The orchestrator.
    pub orchestrator: OrchestratorAccess<'a>,
    /// The sandboxes.
    pub sandboxes: SandboxAccess<'a>,
    /// The provider CLIs of this machine, for the host launcher; none to skip them.
    pub host: Option<&'a dyn RuntimeProvider>,
}

/// Checks that Fogón can work with its orchestrator, that a runtime online runs every provider the
/// profiles ask for, and that the sandbox template is loaded and no pair sandbox holds more than its project's folder.
pub async fn run_doctor(factory: &Factory, inputs: &DoctorInputs<'_>) -> DoctorReport {
    let mut checks = Vec::new();
    let mut notes = Vec::new();
    match inputs.orchestrator {
        OrchestratorAccess::Connect(probe) => {
            orchestrator_checks(probe, factory, &mut checks).await;
        }
        OrchestratorAccess::Local(detail) => {
            checks.push(passed("orchestrator", detail));
            checks.push(passed(
                "runtime local",
                &format!(
                    "inside fogond, launcher {}, {} at once",
                    factory.orchestrator().runtime().launcher.id(),
                    factory.orchestrator().runtime().max_concurrent
                ),
            ));
        }
        OrchestratorAccess::Skip(reason) => checks.push(Check {
            name: "orchestrator".to_owned(),
            status: CheckStatus::Skipped(reason.to_owned()),
        }),
    }
    match inputs.sandboxes {
        SandboxAccess::Facts(facts) => sandbox_checks(facts, &mut checks, &mut notes),
        SandboxAccess::Skip(reason) => checks.push(Check {
            name: "sandboxes".to_owned(),
            status: CheckStatus::Skipped(reason.to_owned()),
        }),
    }
    if let Some(host) = inputs.host {
        host_checks(factory, host, &mut checks);
    }
    DoctorReport { checks, notes }
}

fn passed(name: &str, detail: &str) -> Check {
    Check {
        name: name.to_owned(),
        status: CheckStatus::Passed(detail.to_owned()),
    }
}

fn failed(name: &str, reason: String) -> Check {
    Check {
        name: name.to_owned(),
        status: CheckStatus::Failed(reason),
    }
}

async fn orchestrator_checks(
    probe: &dyn OrchestratorProbe,
    factory: &Factory,
    checks: &mut Vec<Check>,
) {
    match probe.version().await {
        Ok(version) => checks.push(passed("orchestrator", &format!("version {version}"))),
        Err(reason) => {
            checks.push(failed("orchestrator", reason));
            return;
        }
    }
    let runtimes = match probe.runtimes().await {
        Ok(runtimes) => runtimes,
        Err(reason) => {
            checks.push(failed("runtimes", reason));
            return;
        }
    };
    let mut wanted: Vec<Provider> = Vec::new();
    for profile in factory.agent_profiles() {
        if !wanted.contains(&profile.provider) {
            wanted.push(profile.provider);
        }
    }
    if wanted.is_empty() {
        checks.push(passed("runtimes", "no agent profile asks for one"));
    }
    for provider in wanted {
        checks.push(runtime_check(&runtimes, provider));
    }
}

/// An online runtime that runs `provider`.
fn runtime_check(runtimes: &[RuntimeFact], provider: Provider) -> Check {
    let id = provider.id();
    let candidates: Vec<&RuntimeFact> = runtimes
        .iter()
        .filter(|runtime| runtime.providers.iter().any(|p| p == id))
        .collect();
    let name = format!("runtime for {id}");
    if let Some(online) = candidates.iter().find(|runtime| runtime.online) {
        return passed(&name, &format!("{} is online", quote(&online.name)));
    }
    if let Some(offline) = candidates.first() {
        return failed(
            &name,
            format!(
                "{} is offline; its tasks wait until it is back",
                quote(&offline.name)
            ),
        );
    }
    failed(
        &name,
        format!(
            "no runtime runs {id}; start one with 'fogon runtime register' and 'fogon runtime serve'"
        ),
    )
}

fn sandbox_checks(facts: &SandboxFacts, checks: &mut Vec<Check>, notes: &mut Vec<String>) {
    checks.push(if facts.template_present {
        passed(
            "sandboxes",
            &format!(
                "template {}; the runtime makes one sandbox per workspace, agent and project on demand",
                facts.template
            ),
        )
    } else {
        failed(
            "sandboxes",
            format!(
                "the template {} is not loaded: run 'fogon sandbox build'",
                facts.template
            ),
        )
    });
    for fact in &facts.sandboxes {
        match fact {
            SandboxFact::Pair {
                name,
                problem: None,
            } => checks.push(passed(
                &format!("sandbox {name}"),
                "mounts only its project's folder",
            )),
            SandboxFact::Pair {
                name,
                problem: Some(problem),
            } => checks.push(failed(&format!("sandbox {name}"), problem.clone())),
            SandboxFact::Legacy { name, project } => notes.push(format!(
                "{name} is no longer used since D149: remove it with `fogon sandbox down --remove {project}`"
            )),
        }
    }
}

fn host_checks(factory: &Factory, host: &dyn RuntimeProvider, checks: &mut Vec<Check>) {
    let mut providers: Vec<Provider> = Vec::new();
    for profile in factory.agent_profiles() {
        if !providers.contains(&profile.provider) {
            providers.push(profile.provider);
        }
    }
    let statuses = host.status(&providers);
    for provider in providers {
        let id = provider.id();
        let name = format!("host {id} CLI");
        let state = statuses
            .iter()
            .find(|status| status.provider == provider)
            .map_or_else(
                || ProviderState::Failed("no answer from the host".to_owned()),
                |status| status.state.clone(),
            );
        checks.push(match state {
            ProviderState::Installed { version } => passed(&name, &version),
            ProviderState::NotInstalled => failed(&name, format!("{id} is not installed")),
            ProviderState::Unsupported => {
                passed(&name, "not checked: the host only probes claude-code today")
            }
            ProviderState::Failed(reason) => failed(&name, format!("probe failed: {reason}")),
        });
    }
}

/// Whether doctor has anything to say about sandboxes for this factory: local mode with `sbx`.
#[must_use]
pub fn uses_sandboxes(factory: &Factory) -> bool {
    factory.orchestrator().mode() == OrchestratorMode::Local
        && factory.orchestrator().runtime().launcher == LauncherKind::Sbx
}
