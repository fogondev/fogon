//! What the brigade view (read-only, D59) and `fogon permissions install` share: the install
//! inputs taken from the factory, and the permission rules of a role with where each comes from.

use std::collections::BTreeMap;
use std::path::PathBuf;

use crate::factory::domain::{
    Agent, AgentState, AllowRule, Factory, IntegrationGate, Project, ProjectState, Role,
    StackCommands,
};

use crate::workflow::domain::ci_gate::REJECT_LIMIT;
use crate::workflow::domain::transitions::{ProjectSteps, Step, WorkflowPolicy};

use super::pack::{BrigadePack, WorkflowTemplate};
use super::permissions::{
    CiGateProject, CiGateSettings, InstallOptions, McpSettings, PermissionsError,
    PermissionsInstaller, ProjectAgent, check_allow, policies, role_agents,
};
use super::role_policy::RolePolicy;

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
            allow_group_writable_guard: false,
        }
    }
}

/// The inputs of an install: attribution, the agent of each role, the orchestrator host, the home
/// repositories and the stack commands come from the factory (`stack_override` wins over its
/// `stack_commands`); the paths come from `machine`.
///
/// # Errors
/// [`PermissionsError::Refused`] when a role has two or more agents.
pub fn install_inputs(
    factory: &Factory,
    machine: MachinePaths,
    stack_override: Option<StackCommands>,
) -> Result<InstallOptions, PermissionsError> {
    check_allow(factory.agents())?;
    // A project with an agent profile has its own agent, station and memory space (D105).
    let project_agents: Vec<ProjectAgent> = factory
        .projects()
        .iter()
        .filter(|project| factory.profile_of(project).is_some())
        .map(|project| ProjectAgent {
            station: project.name.as_str().to_owned(),
            repos: home_repos(std::slice::from_ref(project)),
        })
        .collect();
    let station_projects: BTreeMap<String, String> = project_agents
        .iter()
        .map(|agent| (agent.station.clone(), agent.station.clone()))
        .collect();
    let (project, agents) = if project_agents.is_empty() {
        (memory_project(factory)?, role_agents(factory.agents())?)
    } else {
        (DEFAULT_MEMORY_PROJECT.to_owned(), station_projects.clone())
    };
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
            projects: station_projects,
            server: machine.mcp_server,
            memory: machine.memory,
            project,
            agents,
        }),
        orchestrator_host: host_of(factory.orchestrator().url()),
        repos: home_repos(factory.projects()),
        ci_gate: None,
        workflow: None,
        allow: allow_by_role(factory.agents()),
    })
}

/// The home repositories of `projects`.
fn home_repos(projects: &[Project]) -> Vec<String> {
    projects
        .iter()
        .flat_map(|project| project.repos.iter().filter(|repo| repo.home))
        .map(|repo| repo.url.clone())
        .collect()
}

/// The memory space of a factory that names no project.
pub const DEFAULT_MEMORY_PROJECT: &str = "default";

/// The one Brasa profile every agent of a project shares (harness v2, S2): memory is the
/// project's, so the space names it and no role or agent splits it.
pub const MEMORY_PROFILE: &str = "project";

/// The project the install's memory belongs to. Roles still have one config directory each, so
/// the project cannot vary per agent yet: the factory names one, or none and then the shared
/// [`DEFAULT_MEMORY_PROJECT`]; several are refused.
fn memory_project(factory: &Factory) -> Result<String, PermissionsError> {
    match factory.projects() {
        [] => Ok(DEFAULT_MEMORY_PROJECT.to_owned()),
        [one] => Ok(one.name.as_str().to_owned()),
        projects => Err(PermissionsError::Refused(format!(
            "memory is per project and the install needs exactly one project, found {} ({})",
            projects.len(),
            projects
                .iter()
                .map(|p| p.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ))),
    }
}

/// What each role's agent was allowed, by role id (one agent per role is checked by `role_agents`).
fn allow_by_role(agents: &[Agent]) -> BTreeMap<String, Vec<AllowRule>> {
    let mut by_role: BTreeMap<String, Vec<AllowRule>> = BTreeMap::new();
    for agent in agents.iter().filter(|agent| !agent.allow.is_empty()) {
        by_role
            .entry(agent.role.id().to_owned())
            .or_default()
            .extend(agent.allow.iter().cloned());
    }
    by_role
}

/// The `workflow` block of every role's policy (ADR 0019), from what `fogon sync` recorded: the
/// agents' ids, each project's id and its rendered workflow (the steps of the template that apply to
/// the project's integration gate). `None` when the factory has no project.
///
/// # Errors
/// [`PermissionsError::Refused`] when an agent or a project is not in the sync state.
pub fn workflow_policy(
    factory: &Factory,
    template: &WorkflowTemplate,
    agents: &[AgentState],
    projects: &[ProjectState],
) -> Result<Option<WorkflowPolicy>, PermissionsError> {
    if factory.projects().is_empty() {
        return Ok(None);
    }
    let not_synced = |what: String| {
        PermissionsError::Refused(format!(
            "{what} is not in the sync state: run fogon sync first"
        ))
    };
    let mut ids = BTreeMap::new();
    for agent in factory.agents() {
        let row = agents
            .iter()
            .find(|row| row.name == agent.name)
            .ok_or_else(|| not_synced(format!("agent {}", agent.name)))?;
        ids.insert(
            agent.role.id().to_owned(),
            row.remote_id.as_str().to_owned(),
        );
    }
    let mut tables = BTreeMap::new();
    for project in factory.projects() {
        let row = projects
            .iter()
            .find(|row| row.name == project.name)
            .ok_or_else(|| not_synced(format!("project {}", project.name)))?;
        let steps = template
            .steps
            .iter()
            .filter(|step| {
                step.when_gate
                    .is_none_or(|gate| gate == project.integration_gate)
            })
            .map(|step| Step {
                status: step.status_key.clone(),
                handler: step.handler.map(|role| role.id().to_owned()),
                next: step.next_status_key.clone(),
                back: step.back_status_key.clone(),
                back_by_kind: step.back_by_kind.clone(),
            })
            .collect();
        tables.insert(row.remote_id.as_str().to_owned(), ProjectSteps { steps });
    }
    Ok(Some(WorkflowPolicy {
        limit: REJECT_LIMIT,
        agents: ids,
        projects: tables,
    }))
}

/// What the `ci-gate` hook needs: the Chief of Staff's id and each `ci` project's id in the
/// orchestrator, as `fogon sync` recorded them. `None` when no project runs the CI gate.
///
/// # Errors
/// [`PermissionsError::Refused`] when a row is missing (sync has not run) or a project has no
/// home repository.
pub fn ci_gate_settings(
    factory: &Factory,
    agents: &[AgentState],
    projects: &[ProjectState],
    gh: PathBuf,
) -> Result<Option<CiGateSettings>, PermissionsError> {
    let mut wanted = Vec::new();
    for project in factory.projects() {
        if project.integration_gate != IntegrationGate::Ci {
            continue;
        }
        let row = projects.iter().find(|row| row.name == project.name);
        let home = project.repos.iter().find(|repo| repo.home);
        let (Some(row), Some(home)) = (row, home) else {
            return Err(PermissionsError::Refused(format!(
                "project {} is not in the sync state: run fogon sync first",
                project.name
            )));
        };
        wanted.push(CiGateProject {
            id: row.remote_id.as_str().to_owned(),
            url: home.url.clone(),
            base: project.base_branch.clone(),
        });
    }
    if wanted.is_empty() {
        return Ok(None);
    }
    let chief_of_staff = factory
        .agents()
        .iter()
        .filter(|agent| agent.role == Role::ChiefOfStaff)
        .find_map(|agent| agents.iter().find(|row| row.name == agent.name))
        .ok_or_else(|| {
            PermissionsError::Refused(
                "the Chief of Staff is not in the sync state: run fogon sync first".to_owned(),
            )
        })?;
    Ok(Some(CiGateSettings {
        gh,
        chief_of_staff: chief_of_staff.remote_id.as_str().to_owned(),
        projects: wanted,
    }))
}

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

/// One generated file of one role, as an install would write it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenderedFile {
    /// The role id.
    pub role: String,
    /// `policy.json`, `mcp.json` or `settings.json`.
    pub name: String,
    /// The exact content.
    pub content: String,
}

/// Where a permission rule comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuleSource {
    /// The role's `ROLE.md`.
    Role,
    /// The project's stack commands (`stack_commands` of the factory).
    StackCommands,
    /// What the human allowed from an approval card (`agents[].allow` of the factory).
    Factory,
}

impl RuleSource {
    /// The word the API uses.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Role => "role",
            Self::StackCommands => "stack_commands",
            Self::Factory => "factory",
        }
    }
}

/// One entry of a role's generated `policy.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PermissionRule {
    /// `write: <glob>`, `command: <program>`, ...
    pub rule: String,
    /// Where it comes from.
    pub source: RuleSource,
}

/// What the brigade view shows of a role's configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StationConfig {
    /// Every entry of the role's policy, in `policy.json` order.
    pub rules: Vec<PermissionRule>,
    /// The role's rendered `settings.json`.
    pub settings: String,
    /// The role's rendered `policy.json`: what the guard enforces for it.
    pub policy: String,
}

/// The rules of a policy, in `policy.json` field and list order. The commands after the first
/// `role_commands` came from the stack list.
#[must_use]
pub fn permission_rules(
    policy: &RolePolicy,
    (role_commands, role_multica): (usize, usize),
    allowed: &[AllowRule],
) -> Vec<PermissionRule> {
    let role = |rule: String| PermissionRule {
        rule,
        source: RuleSource::Role,
    };
    let mut rules: Vec<PermissionRule> = Vec::new();
    rules.extend(
        policy
            .write
            .iter()
            .map(|glob| role(format!("write: {glob}"))),
    );
    rules.extend(
        policy
            .deny_write
            .iter()
            .map(|glob| role(format!("deny_write: {glob}"))),
    );
    rules.extend(
        policy
            .commands
            .iter()
            .enumerate()
            .map(|(index, program)| PermissionRule {
                rule: format!("command: {program}"),
                source: if index < role_commands {
                    RuleSource::Role
                } else if allowed.contains(&AllowRule::Command(program.clone())) {
                    RuleSource::Factory
                } else {
                    RuleSource::StackCommands
                },
            }),
    );
    rules.extend(
        policy
            .multica
            .iter()
            .enumerate()
            .map(|(index, words)| PermissionRule {
                rule: format!("multica: {words}"),
                source: if index >= role_multica
                    && allowed.contains(&AllowRule::Multica(words.clone()))
                {
                    RuleSource::Factory
                } else {
                    RuleSource::Role
                },
            }),
    );
    rules.push(role(format!("network: {}", policy.network)));
    if let Some(scope) = policy.git_scope {
        rules.push(role(format!("git_scope: {}", scope.as_str())));
    }
    rules.extend(
        policy
            .gh
            .iter()
            .flatten()
            .map(|words| role(format!("gh: {words}"))),
    );
    rules
}

/// The permission rules and the rendered `settings.json` of one role, computed by the code an
/// install runs, without writing anything.
///
/// # Errors
/// [`PermissionsError`] when the pack is invalid.
pub fn station_config(
    pack: &dyn BrigadePack,
    installer: &dyn PermissionsInstaller,
    options: &InstallOptions,
    role: Role,
) -> Result<StationConfig, PermissionsError> {
    let all = policies(pack, options)?;
    let own = pack.role(role)?.permissions;
    let policy = all
        .iter()
        .find(|policy| policy.role == role.id())
        .ok_or_else(|| PermissionsError::Refused(format!("no policy for role {}", role.id())))?;
    let rendered = installer.render(&all, options);
    let file = |name: &str| {
        rendered
            .iter()
            .find(|file| file.role == role.id() && file.name == name)
            .map(|file| file.content.clone())
    };
    let settings = file("settings.json")
        .ok_or_else(|| PermissionsError::Refused("no settings for the role".to_owned()))?;
    let policy_file = file("policy.json")
        .ok_or_else(|| PermissionsError::Refused("no policy for the role".to_owned()))?;
    Ok(StationConfig {
        rules: permission_rules(
            policy,
            (own.commands.len(), own.multica.names().len()),
            options.allow.get(role.id()).map_or(&[], Vec::as_slice),
        ),
        settings,
        policy: policy_file,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::application::test_support::FakePack;
    use crate::factory::domain::RolePermissions;

    fn policy(stack: &[&str]) -> RolePolicy {
        let permissions = RolePermissions {
            write: vec!["src/**".to_owned()],
            deny_write: vec!["Makefile".to_owned()],
            commands: vec!["git".to_owned(), "make".to_owned()],
            stack_commands: true,
            gh: Some(crate::factory::domain::GhCommands::new(vec![
                "pr view".to_owned(),
            ])),
            git_scope: Some(crate::factory::domain::GitScope::Workdir),
            ..RolePermissions::default()
        };
        crate::factory::application::role_policy(
            Role::Developer,
            &permissions,
            &StackCommands::new(stack.iter().map(|s| (*s).to_owned()).collect()),
        )
    }

    fn rules(policy: &RolePolicy) -> Vec<(String, &'static str)> {
        permission_rules(policy, (2, 0), &[])
            .into_iter()
            .map(|rule| (rule.rule, rule.source.id()))
            .collect()
    }

    #[test]
    fn every_policy_entry_is_a_rule_in_order_and_stack_commands_say_so() {
        let found = rules(&policy(&["cargo", "make"]));
        let expected = [
            ("write: src/**", "role"),
            ("deny_write: Makefile", "role"),
            ("command: git", "role"),
            ("command: make", "role"),
            ("command: cargo", "stack_commands"),
            ("command: make", "stack_commands"),
            ("network: false", "role"),
            ("git_scope: workdir", "role"),
            ("gh: pr view", "role"),
        ];
        let expected: Vec<(String, &str)> = expected
            .into_iter()
            .map(|(rule, source)| (rule.to_owned(), source))
            .collect();
        assert_eq!(found, expected);
    }

    #[test]
    fn without_a_stack_list_no_rule_comes_from_it() {
        assert!(
            rules(&policy(&[]))
                .iter()
                .all(|(_, source)| *source == "role")
        );
    }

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

    #[test]
    fn a_pack_role_has_a_station_config_through_the_installer() {
        struct Renders;
        impl PermissionsInstaller for Renders {
            fn install(
                &self,
                _: &[RolePolicy],
                _: &InstallOptions,
            ) -> Result<super::super::InstallReport, PermissionsError> {
                Err(PermissionsError::Io("never".to_owned()))
            }
            fn recorded_options(
                &self,
                _: &std::path::Path,
            ) -> Result<InstallOptions, PermissionsError> {
                Err(PermissionsError::Io("never".to_owned()))
            }
            fn check(
                &self,
                _: &[RolePolicy],
                _: &InstallOptions,
            ) -> Result<Vec<super::super::Drift>, PermissionsError> {
                Ok(Vec::new())
            }
            fn render(&self, policies: &[RolePolicy], _: &InstallOptions) -> Vec<RenderedFile> {
                policies
                    .iter()
                    .flat_map(|policy| {
                        ["settings.json", "policy.json"].map(|name| RenderedFile {
                            role: policy.role.clone(),
                            name: name.to_owned(),
                            content: format!("{name} of {}", policy.role),
                        })
                    })
                    .collect()
            }
        }
        let options = InstallOptions {
            project_agents: Vec::new(),
            os_sandbox: true,
            open_commands: false,
            dir: PathBuf::from("/d"),
            guard: PathBuf::from("/g"),
            stack_commands: StackCommands::default(),
            allow_group_writable_guard: false,
            attribution: true,
            mcp: None,
            orchestrator_host: None,
            repos: Vec::new(),
            ci_gate: None,
            workflow: None,
            allow: std::collections::BTreeMap::new(),
        };
        let config = station_config(&FakePack, &Renders, &options, Role::Qa);
        assert_eq!(config.unwrap().settings, "settings.json of qa");
    }
}
