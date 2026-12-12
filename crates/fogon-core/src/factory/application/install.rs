//! What an install takes from the factory: the inputs of `fogon permissions install` and the
//! station policy the daemon checks a guard refusal against.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::factory::domain::{AllowRule, Factory, Project, StackCommands};

use super::install_port::{
    InstallOptions, McpSettings, PermissionsError, PermissionsInstaller, ProjectAgent, check_allow,
    policies,
};

/// The machine paths an install needs, which only the machine that installs knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachinePaths {
    /// Where the files go.
    pub dir: PathBuf,
    /// The guard executable.
    pub guard: PathBuf,
    /// The `fogon-mcp` executable.
    pub mcp_server: PathBuf,
    /// Brasa's database file.
    pub memory: PathBuf,
    /// The state database file the problem reports go to (D103).
    pub state: PathBuf,
    /// Accept a guard writable by its group.
    pub allow_group_writable_guard: bool,
}

impl MachinePaths {
    /// Fixed placeholders for the agents' machine paths, for a view that only renders. They are
    /// not valid install paths (`<` is refused), so they can never be installed by mistake.
    #[must_use]
    pub fn placeholders() -> Self {
        Self {
            dir: PathBuf::from("<agents-home>/.fogon"),
            guard: PathBuf::from("<fogon>"),
            mcp_server: PathBuf::from("<fogon-mcp>"),
            memory: PathBuf::from("<agents-home>/.fogon/brasa/memory.db"),
            state: PathBuf::from("<agents-home>/.fogon/state.db"),
            allow_group_writable_guard: false,
        }
    }
}

/// The inputs of an install: attribution, the agent of each project, the orchestrator host and
/// the stack commands come from the factory (`stack_override` wins over its `stack_commands`);
/// the paths come from `machine`.
///
/// # Errors
/// [`PermissionsError::Refused`] when an allow rule may never be granted.
pub fn install_inputs(
    factory: &Factory,
    machine: MachinePaths,
    stack_override: Option<StackCommands>,
) -> Result<InstallOptions, PermissionsError> {
    let project_agents: Vec<ProjectAgent> = factory
        .projects()
        .iter()
        .map(|project| ProjectAgent {
            station: project.name.as_str().to_owned(),
            repos: home_repos(project),
            limits: factory
                .profile_of(project)
                .and_then(|profile| profile.limits),
        })
        .collect();
    install_inputs_over(factory, project_agents, machine, stack_override)
}

/// [`install_inputs`] for stations the caller already knows (the projects the orchestrator holds
/// rather than the ones `factory.yaml` lists); everything else still comes from the factory.
///
/// # Errors
/// [`PermissionsError::Refused`] when an allow rule may never be granted.
pub fn install_inputs_over(
    factory: &Factory,
    project_agents: Vec<ProjectAgent>,
    machine: MachinePaths,
    stack_override: Option<StackCommands>,
) -> Result<InstallOptions, PermissionsError> {
    check_allow(factory.allow())?;
    let projects: BTreeMap<String, String> = project_agents
        .iter()
        .map(|agent| (agent.station.clone(), agent.station.clone()))
        .collect();
    let allow: BTreeMap<String, Vec<AllowRule>> = factory
        .allow()
        .iter()
        .filter(|(_, rules)| !rules.is_empty())
        .map(|(project, rules)| (project.as_str().to_owned(), rules.clone()))
        .collect();
    Ok(InstallOptions {
        project_agents,
        os_sandbox: true,
        open_commands: false,
        dir: machine.dir,
        guard: machine.guard,
        stack_commands: stack_override.unwrap_or_else(|| factory.stack_commands().clone()),
        allow_group_writable_guard: machine.allow_group_writable_guard,
        attribution: factory.attribution(),
        mcp: Some(McpSettings {
            projects,
            server: machine.mcp_server,
            memory: machine.memory,
            state: machine.state,
        }),
        orchestrator_host: factory.orchestrator().url().and_then(host_of),
        allow,
    })
}

/// The home repositories of `project`.
fn home_repos(project: &Project) -> Vec<String> {
    project
        .repos
        .iter()
        .filter(|repo| repo.home)
        .map(|repo| repo.url.clone())
        .collect()
}

/// The one Brasa profile every agent of a project shares (harness v2, S2): memory is the
/// project's, so the space names it and no agent splits it.
pub const MEMORY_PROFILE: &str = "project";

/// The host of an `http(s)://host[:port]/...` URL; `None` for anything else.
#[must_use]
pub fn host_of(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let host = authority.rsplit('@').next()?.split(':').next()?;
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// One generated file of one station, as an install would write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedFile {
    /// The station id.
    pub station: String,
    /// `policy.json`, `mcp.json` or `settings.json`.
    pub name: String,
    /// The exact content.
    pub content: String,
}

/// The rendered `settings.json` and `policy.json` of one station, computed by the code an install
/// runs, without writing anything.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationConfig {
    /// The station's rendered `settings.json`.
    pub settings: String,
    /// The station's rendered `policy.json`: what the guard enforces for it.
    pub policy: String,
}

/// The configuration of one station, as an install would write it.
///
/// # Errors
/// [`PermissionsError::Refused`] when the options have no such station.
pub fn station_config(
    installer: &dyn PermissionsInstaller,
    options: &InstallOptions,
    station: &str,
) -> Result<StationConfig, PermissionsError> {
    let all = policies(options);
    if !all.iter().any(|policy| policy.station == station) {
        return Err(PermissionsError::Refused(format!(
            "no policy for station {station}"
        )));
    }
    let rendered = installer.render(&all, options);
    let file = |name: &str| {
        rendered
            .iter()
            .find(|file| file.station == station && file.name == name)
            .map(|file| file.content.clone())
    };
    let missing = |what: &str| PermissionsError::Refused(format!("no {what} for the station"));
    Ok(StationConfig {
        settings: file("settings.json").ok_or_else(|| missing("settings"))?,
        policy: file("policy.json").ok_or_else(|| missing("policy"))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_of_an_orchestrator_url() {
        for (url, host) in [
            ("https://m.example.com", Some("m.example.com")),
            ("https://M.Example.com:8443/api?x=1", Some("m.example.com")),
            ("http://user@10.0.0.5:8090/", Some("10.0.0.5")),
            ("ftp://m.example.com", None),
            ("https://", None),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
    }

    #[test]
    fn placeholders_are_not_installable_paths() {
        let paths = MachinePaths::placeholders();
        for path in [&paths.dir, &paths.guard, &paths.mcp_server, &paths.memory] {
            assert!(path.to_string_lossy().contains('<'), "{path:?}");
        }
    }
}
