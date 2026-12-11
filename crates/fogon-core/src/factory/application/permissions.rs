use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::factory::domain::{Agent, AllowRule, Role, StackCommands};
use crate::workflow::domain::transitions::WorkflowPolicy;

use super::agent_policy::agent_policy;
use super::brigade::RenderedFile;
use super::pack::{BrigadePack, PackError};
use super::role_policy::{RolePolicy, role_policy};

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
    /// The project's toolchain commands, added to the roles that ask for them.
    pub stack_commands: StackCommands,
    /// Accept a guard (or a directory above it) that is writable by its group.
    pub allow_group_writable_guard: bool,
    /// Add Fogón's attribution (commit trailer and pull request footer) to the generated
    /// settings (D49). The text is fixed by the adapter.
    pub attribution: bool,
    /// How the memory MCP server starts for each role (ADR 0010); `None` writes no `mcp.json`.
    pub mcp: Option<McpSettings>,
    /// The orchestrator's host, which the roles' sandbox lets `multica` reach (D68). Read from
    /// the factory configuration, never written into the repository.
    pub orchestrator_host: Option<String>,
    /// The home repository of each project (`https://`), which the hook before each turn clones
    /// into the run directory (D70). Read from the factory configuration.
    pub repos: Vec<String>,
    /// What the `ci-gate` role's hook needs (D76); `None` writes that role no hook, so its run
    /// would only say that the hook is missing.
    pub ci_gate: Option<CiGateSettings>,
    /// Claude Code's OS sandbox in every role's settings (D68). `false` only where a microVM is
    /// the boundary instead: the Docker Sandboxes runtime (D82).
    pub os_sandbox: bool,
    /// D83: every role's policy opens its command allow-list. Only inside a microVM (D82).
    pub open_commands: bool,
    /// The `workflow` block of every role's policy (ADR 0019); `None` leaves the guard's
    /// transition rule off.
    pub workflow: Option<WorkflowPolicy>,
    /// What each role's agent was allowed from an approval card (`agents[].allow`, D59), by role
    /// id. It reaches the role's `policy.json`; the install re-checks every entry (CISO F2).
    pub allow: BTreeMap<String, Vec<AllowRule>>,
    /// The projects that have an agent (D105): the install writes one station for each, named like
    /// the project, with the policy of [`agent_policy`]. Empty installs the roles of the old
    /// brigade; E4 drops that path.
    pub project_agents: Vec<ProjectAgent>,
}

impl InstallOptions {
    /// The repositories the hook before each turn of station `station` clones: the project's
    /// own when the station is a project's agent, else the factory's.
    #[must_use]
    pub fn repos_of(&self, station: &str) -> &[String] {
        self.project_agents
            .iter()
            .find(|agent| agent.station == station)
            .map_or(self.repos.as_slice(), |agent| agent.repos.as_slice())
    }
}

/// The agent of one project in an install (D105).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectAgent {
    /// The station id: the project's name. It names the agent's directory under `roles/`.
    pub station: String,
    /// The home repositories of the project the agent's hook clones (`https://`).
    pub repos: Vec<String>,
}

/// The inputs of the `ci-gate` role's `fogon gate integration` hook (D76).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiGateSettings {
    /// The `gh` executable (an absolute path).
    pub gh: PathBuf,
    /// The Chief of Staff's agent id in the orchestrator, who gets the issue when the gate blocks.
    pub chief_of_staff: String,
    /// Each project that runs the CI gate.
    pub projects: Vec<CiGateProject>,
}

/// A project the CI gate decides for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CiGateProject {
    /// The project's id in the orchestrator.
    pub id: String,
    /// The home repository (`https://github.com/<owner>/<repo>`).
    pub url: String,
    /// The branch pull requests must target.
    pub base: String,
}

/// What the generated `mcp.json` of each role needs.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct McpSettings {
    /// The `fogon-mcp` executable (an absolute path).
    pub server: PathBuf,
    /// Brasa's database file (an absolute path under `<home>/.fogon/`).
    pub memory: PathBuf,
    /// The project whose memory every agent of this install reads and writes: Brasa's space.
    /// Memory is the project's, never the role's.
    pub project: String,
    /// The one agent of each role, by role id. A role with no agent gets no `mcp.json`.
    pub agents: BTreeMap<String, String>,
    /// The project of each station that has its own, by station id (D105): its memory server and
    /// hooks get `--project <that project>` and never `project`. The station's agent cannot
    /// choose another one.
    pub projects: BTreeMap<String, String>,
}

impl McpSettings {
    /// The project whose memory the station `station` reads and writes.
    #[must_use]
    pub fn project_of(&self, station: &str) -> &str {
        self.projects.get(station).map_or(&self.project, |p| p)
    }
}

/// The one agent of each role of the factory, by role id.
///
/// # Errors
/// [`PermissionsError::Refused`] naming the agents when a role has two or more: per-role
/// config directories cannot tell them apart.
pub fn role_agents(agents: &[Agent]) -> Result<BTreeMap<String, String>, PermissionsError> {
    let mut by_role: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for agent in agents {
        by_role
            .entry(agent.role.id().to_owned())
            .or_default()
            .push(agent.name.as_str());
    }
    let mut found = BTreeMap::new();
    for (role, names) in by_role {
        match names.as_slice() {
            [one] => {
                found.insert(role, (*one).to_owned());
            }
            _ => {
                return Err(PermissionsError::Refused(format!(
                    "role {role} has {} agents ({}): the memory server needs exactly one per role",
                    names.len(),
                    names.join(", ")
                )));
            }
        }
    }
    Ok(found)
}

/// What an install wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    /// Every file written, manifest last.
    pub written: Vec<PathBuf>,
    /// The hook command of the first role, as an example for the person installing.
    pub hook_command: String,
}

/// One way the installed files differ from what this build would generate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Drift(pub String);

/// Why permissions could not be installed or checked.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PermissionsError {
    /// The brigade pack cannot be read.
    #[error(transparent)]
    Pack(#[from] PackError),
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

/// Port to the place where the roles' permission files live.
pub trait PermissionsInstaller {
    /// Validates everything, then writes the files of every policy and the manifest.
    ///
    /// # Errors
    /// [`PermissionsError`] when an input is refused or a write fails.
    fn install(
        &self,
        policies: &[RolePolicy],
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
        policies: &[RolePolicy],
        options: &InstallOptions,
    ) -> Result<Vec<Drift>, PermissionsError>;

    /// The files `install` would write for `policies` and `options`, without touching the
    /// filesystem and without validating the options (the brigade view renders with
    /// placeholder paths).
    fn render(&self, policies: &[RolePolicy], options: &InstallOptions) -> Vec<RenderedFile>;
}

pub(super) fn policies(
    pack: &dyn BrigadePack,
    options: &InstallOptions,
) -> Result<Vec<RolePolicy>, PermissionsError> {
    if !options.project_agents.is_empty() {
        return Ok(options
            .project_agents
            .iter()
            .map(|agent| agent_policy(&agent.station, &options.stack_commands))
            .collect());
    }
    Role::ALL
        .into_iter()
        .map(|role| {
            let mut policy =
                role_policy(role, &pack.role(role)?.permissions, &options.stack_commands);
            // What the human allowed from an approval card joins the role's own lists: the guard
            // reads one `commands` and one `multica`, so the policy file stays the single source
            // (D17).
            for rule in options.allow.get(role.id()).into_iter().flatten() {
                let (list, entry) = match rule {
                    AllowRule::Command(program) => (&mut policy.commands, program),
                    AllowRule::Multica(words) => (&mut policy.multica, words),
                };
                if !list.contains(entry) {
                    list.push(entry.clone());
                }
            }
            Ok(policy)
        })
        .collect()
}

/// Re-checks every `allow` entry of the agents against the lists the guard and the approval cards
/// share (CISO F2): one line per bad entry, so a hand-edited `factory.yaml` cannot slip a program
/// that runs code, or a `multica` subcommand a role may never have, into a policy.
///
/// # Errors
/// [`PermissionsError::Refused`] with one line per entry that can never be allowed.
pub(super) fn check_allow(agents: &[Agent]) -> Result<(), PermissionsError> {
    let lines: Vec<String> = agents
        .iter()
        .flat_map(|agent| {
            agent.allow.iter().filter_map(|rule| {
                rule.check().err().map(|why| {
                    format!(
                        "agent {}: allow {} refused: {why}",
                        agent.name,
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

/// Installs the permissions of every role of the pack.
///
/// # Errors
/// [`PermissionsError`] when the pack is invalid, an input is refused or a write fails.
pub fn install_role_permissions(
    pack: &dyn BrigadePack,
    installer: &dyn PermissionsInstaller,
    options: &InstallOptions,
) -> Result<InstallReport, PermissionsError> {
    installer.install(&policies(pack, options)?, options)
}

/// Reports how the installed files differ from what this build would generate, using the
/// inputs the install recorded. An unusable manifest is a drift, not a failure.
///
/// # Errors
/// [`PermissionsError`] when the pack is invalid or the comparison cannot be made.
pub fn check_role_permissions(
    pack: &dyn BrigadePack,
    installer: &dyn PermissionsInstaller,
    dir: &Path,
) -> Result<Vec<Drift>, PermissionsError> {
    let options = match installer.recorded_options(dir) {
        Ok(options) => options,
        Err(error @ PermissionsError::Manifest(_)) => return Ok(vec![Drift(error.to_string())]),
        Err(error) => return Err(error),
    };
    installer.check(&policies(pack, &options)?, &options)
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;
    use crate::factory::application::test_support::FakePack;

    #[derive(Default)]
    struct FakeInstaller {
        installed: RefCell<Vec<(Vec<String>, Vec<String>)>>,
        manifest: Option<InstallOptions>,
    }

    impl PermissionsInstaller for FakeInstaller {
        fn install(
            &self,
            policies: &[RolePolicy],
            options: &InstallOptions,
        ) -> Result<InstallReport, PermissionsError> {
            self.installed.borrow_mut().push((
                policies.iter().map(|policy| policy.role.clone()).collect(),
                options.stack_commands.names().to_vec(),
            ));
            Ok(InstallReport {
                written: vec![],
                hook_command: String::new(),
            })
        }

        fn recorded_options(&self, _: &Path) -> Result<InstallOptions, PermissionsError> {
            self.manifest
                .clone()
                .ok_or_else(|| PermissionsError::Manifest("missing".to_owned()))
        }

        fn check(
            &self,
            policies: &[RolePolicy],
            options: &InstallOptions,
        ) -> Result<Vec<Drift>, PermissionsError> {
            Ok(vec![Drift(format!(
                "{} roles, stack {:?}",
                policies.len(),
                options.stack_commands.names()
            ))])
        }

        fn render(&self, _: &[RolePolicy], _: &InstallOptions) -> Vec<RenderedFile> {
            Vec::new()
        }
    }

    fn options(stack: &[&str]) -> InstallOptions {
        InstallOptions {
            project_agents: Vec::new(),
            os_sandbox: true,
            open_commands: false,
            dir: PathBuf::from("/d"),
            guard: PathBuf::from("/g"),
            stack_commands: StackCommands::new(stack.iter().map(|s| (*s).to_owned()).collect()),
            allow_group_writable_guard: false,
            attribution: true,
            mcp: None,
            orchestrator_host: None,
            repos: Vec::new(),
            ci_gate: None,
            workflow: None,
            allow: BTreeMap::new(),
        }
    }

    fn agent(name: &str, role: Role) -> Agent {
        Agent {
            name: name.parse().expect("a valid name"),
            display_name: None,
            role,
            provider: crate::factory::domain::Provider::ClaudeCode,
            runtime: "rt".parse().expect("a valid name"),
            personality: None,
            autonomy: crate::factory::domain::Level::Medium,
            verbosity: crate::factory::domain::Level::Medium,
            strictness: crate::factory::domain::Level::Medium,
            allow: Vec::new(),
        }
    }

    #[test]
    fn each_role_resolves_to_its_one_agent() {
        let found = role_agents(&[
            agent("arch", Role::Architect),
            agent("dev", Role::Developer),
        ]);
        let found = found.unwrap();
        assert_eq!(found["architect"], "arch");
        assert_eq!(found["developer"], "dev");
    }

    #[test]
    fn a_role_with_two_agents_is_refused_naming_them() {
        let error = role_agents(&[agent("d1", Role::Developer), agent("d2", Role::Developer)])
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("developer") && error.contains("d1, d2"),
            "{error}"
        );
    }

    #[test]
    fn install_builds_one_policy_per_role_in_pack_order() {
        let fake = FakeInstaller::default();
        let result = install_role_permissions(&FakePack, &fake, &options(&["node"]));
        assert!(result.is_ok());
        let calls = fake.installed.borrow();
        assert_eq!(
            calls[0].0,
            [
                "chief-of-staff",
                "architect",
                "developer",
                "devops",
                "ciso",
                "qa",
                "ci-gate"
            ]
        );
        assert_eq!(calls[0].1, ["node"]);
    }

    #[test]
    fn check_uses_the_recorded_inputs() {
        let installer = FakeInstaller {
            manifest: Some(options(&["cargo"])),
            ..FakeInstaller::default()
        };
        let drift = check_role_permissions(&FakePack, &installer, Path::new("/d"));
        assert_eq!(
            drift,
            Ok(vec![Drift("7 roles, stack [\"cargo\"]".to_owned())])
        );
    }

    #[test]
    fn check_without_a_manifest_reports_it_as_drift() {
        let drift = check_role_permissions(&FakePack, &FakeInstaller::default(), Path::new("/d"));
        assert_eq!(drift, Ok(vec![Drift("manifest: missing".to_owned())]));
    }
}
