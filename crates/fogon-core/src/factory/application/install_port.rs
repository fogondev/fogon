use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::factory::domain::{AllowRule, Limits, StackCommands};

use super::agent_policy::{AgentPolicy, agent_policy};
use super::install::RenderedFile;

/// What an install or a check works with.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent install switches, each its own option"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallOptions {
    /// Where the files go (an absolute path).
    pub dir: PathBuf,
    /// The program the hook runs (an absolute path).
    pub guard: PathBuf,
    /// The project's toolchain commands, added to every agent's commands.
    pub stack_commands: StackCommands,
    /// Accept a guard (or a directory above it) that is writable by its group.
    pub allow_group_writable_guard: bool,
    /// Add Fogón's attribution (commit trailer and pull request footer) to the generated
    /// settings (D49). The text is fixed by the adapter.
    pub attribution: bool,
    /// How the memory MCP server starts for each agent (ADR 0010); `None` writes no `mcp.json`.
    pub mcp: Option<McpSettings>,
    /// The orchestrator's host, which the agents' sandbox lets `multica` reach (D68). Read from
    /// the factory configuration, never written into the repository.
    pub orchestrator_host: Option<String>,
    /// Claude Code's OS sandbox in every agent's settings (D68). `false` only where a microVM is
    /// the boundary instead: the Docker Sandboxes runtime (D82).
    pub os_sandbox: bool,
    /// D83: every agent's policy opens its command allow-list. Only inside a microVM (D82).
    pub open_commands: bool,
    /// What each project's agent was allowed from an approval card (`allow`, D59), by station
    /// id. It reaches the station's `policy.json`; the install re-checks every entry (CISO F2).
    pub allow: BTreeMap<String, Vec<AllowRule>>,
    /// The projects that have an agent (D105): the install writes one station for each, named like
    /// the project, with the policy of [`agent_policy`]. Nothing else is installed.
    pub project_agents: Vec<ProjectAgent>,
}

impl InstallOptions {
    /// The repositories the hook before each turn of station `station` clones: the project's
    /// own; none for an unknown station.
    #[must_use]
    pub fn repos_of(&self, station: &str) -> &[String] {
        self.project_agents
            .iter()
            .find(|agent| agent.station == station)
            .map_or(&[], |agent| agent.repos.as_slice())
    }
}

/// The agent of one project in an install (D105).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAgent {
    /// The station id: the project's name. It names the agent's directory under `stations/`.
    pub station: String,
    /// The home repositories of the project the agent's hook clones (`https://`).
    pub repos: Vec<String>,
    /// The limits of a run, from the agent's profile (D103); the turn meter shows them.
    pub limits: Option<Limits>,
}

/// What the generated `mcp.json` of each agent needs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct McpSettings {
    /// The `fogon-mcp` executable (an absolute path).
    pub server: PathBuf,
    /// Brasa's database file (an absolute path under `<home>/.fogon/`).
    pub memory: PathBuf,
    /// The state database file (an absolute path), where `report_problem` keeps its reports
    /// (D103). Empty: the server is started without one and the tool says nothing was kept.
    pub state: PathBuf,
    /// The project of each station, by station id (D105): its memory server and hooks get
    /// `--project <that project>`. The station's agent cannot choose another one. A station
    /// that is not here gets no `mcp.json`.
    pub projects: BTreeMap<String, String>,
}

impl McpSettings {
    /// The project whose memory the station `station` reads and writes, if it has one.
    #[must_use]
    pub fn project_of(&self, station: &str) -> Option<&str> {
        self.projects.get(station).map(String::as_str)
    }
}

/// What an install wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    /// Every file written, manifest last.
    pub written: Vec<PathBuf>,
    /// The hook command of the first station, as an example for the person installing.
    pub hook_command: String,
}

/// One way the installed files differ from what this build would generate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift(pub String);

/// Why permissions could not be installed or checked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PermissionsError {
    /// An input is not acceptable; nothing was written.
    #[error("{0}")]
    Refused(String),
    /// Reading or writing a file failed.
    #[error("{0}")]
    Io(String),
    /// The manifest of a previous install cannot be used.
    #[error("manifest: {0}")]
    Manifest(String),
}

/// Port to the place where the agents' permission files live.
pub trait PermissionsInstaller {
    /// Validates everything, then writes the files of every policy and the manifest.
    ///
    /// # Errors
    /// [`PermissionsError`] when an input is refused or a write fails.
    fn install(
        &self,
        policies: &[AgentPolicy],
        options: &InstallOptions,
    ) -> Result<InstallReport, PermissionsError>;

    /// The inputs recorded by the last install in `dir`.
    ///
    /// # Errors
    /// [`PermissionsError::Manifest`] when there is none or it cannot be used.
    fn recorded_options(&self, dir: &Path) -> Result<InstallOptions, PermissionsError>;

    /// Compares the installed files with what `policies` and `options` would produce.
    ///
    /// # Errors
    /// [`PermissionsError`] when the comparison itself cannot be made.
    fn check(
        &self,
        policies: &[AgentPolicy],
        options: &InstallOptions,
    ) -> Result<Vec<Drift>, PermissionsError>;

    /// The files `install` would write for `policies` and `options`, without touching the
    /// filesystem and without validating the options (the stations view renders with
    /// placeholder paths).
    fn render(&self, policies: &[AgentPolicy], options: &InstallOptions) -> Vec<RenderedFile>;
}

/// The policy of each station: [`agent_policy`] plus what the human allowed from an approval
/// card for that station (D59). The guard reads one `commands` and one `multica`, so the policy
/// file stays the single source (D17).
pub(super) fn policies(options: &InstallOptions) -> Vec<AgentPolicy> {
    options
        .project_agents
        .iter()
        .map(|agent| {
            let mut policy = agent_policy(&agent.station, &options.stack_commands);
            policy.limits = agent.limits;
            policy.turn_meter = agent.limits.is_some();
            for rule in options.allow.get(&agent.station).into_iter().flatten() {
                let (list, entry) = match rule {
                    AllowRule::Command(program) => (&mut policy.commands, program),
                    AllowRule::Multica(words) => (&mut policy.multica, words),
                };
                if !list.contains(entry) {
                    list.push(entry.clone());
                }
            }
            policy
        })
        .collect()
}

/// Refuses an allow rule that may never be granted (CISO F2), naming the project.
pub(super) fn check_allow(
    allow: &[(crate::shared::domain::Name, Vec<AllowRule>)],
) -> Result<(), PermissionsError> {
    let lines: Vec<String> = allow
        .iter()
        .flat_map(|(project, rules)| {
            rules.iter().filter_map(move |rule| {
                rule.check().err().map(|why| {
                    format!(
                        "project {project}: allow {} refused: {why}",
                        crate::shared::domain::quote(&rule.describe())
                    )
                })
            })
        })
        .collect();
    if lines.is_empty() {
        Ok(())
    } else {
        Err(PermissionsError::Refused(lines.join("\n")))
    }
}

/// Installs the permissions of every project's agent.
///
/// # Errors
/// [`PermissionsError`] when the pack is invalid, an input is refused or a write fails.
pub fn install_permissions(
    installer: &dyn PermissionsInstaller,
    options: &InstallOptions,
) -> Result<InstallReport, PermissionsError> {
    installer.install(&policies(options), options)
}

/// Reports how the installed files differ from what this build would generate, using the
/// inputs the install recorded. An unusable manifest is a drift, not a failure.
///
/// # Errors
/// [`PermissionsError`] when the pack is invalid or the comparison cannot be made.
pub fn check_permissions(
    installer: &dyn PermissionsInstaller,
    dir: &Path,
) -> Result<Vec<Drift>, PermissionsError> {
    let options = match installer.recorded_options(dir) {
        Ok(options) => options,
        Err(error @ PermissionsError::Manifest(_)) => return Ok(vec![Drift(error.to_string())]),
        Err(error) => return Err(error),
    };
    installer.check(&policies(&options), &options)
}
