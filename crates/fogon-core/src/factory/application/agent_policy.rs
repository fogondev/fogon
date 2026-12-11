//! The policy of a project's agent (D105): one policy for the one agent of a project, built from
//! what the Developer and QA policies of the old brigade allowed.

use crate::factory::domain::StackCommands;

use super::role_policy::RolePolicy;

/// What the agent of a project may write: the repository, except the files that gate the work
/// (CI, linters, the toolchain, the scripts the gates run). A change there goes through the
/// guard's refusal and the human's approval card (D59, D80, D81).
const DENY_WRITE: [&str; 20] = [
    ".fogon/scope.md",
    ".github/**",
    "Makefile",
    "deny.toml",
    "clippy.toml",
    ".clippy.toml",
    "rustfmt.toml",
    ".rustfmt.toml",
    "rust-toolchain",
    "rust-toolchain.toml",
    "_typos.toml",
    "typos.toml",
    ".typos.toml",
    ".cargo/**",
    "scripts/**",
    "biome.json",
    "pnpm-workspace.yaml",
    "package.json",
    "pnpm-lock.yaml",
    "apps/desktop/src-tauri/deny.toml",
];

/// The programs the agent may run before the project's stack commands: the union of the
/// Developer's and QA's lists.
const COMMANDS: [&str; 7] = [
    "multica",
    "git",
    "gh",
    "docker",
    "make",
    "fogon handoff",
    "fogon qa run",
];

/// The `multica` subcommand paths: the Developer's list, which contains QA's.
const MULTICA: [&str; 15] = [
    "version",
    "attachment download",
    "issue get",
    "issue list",
    "issue children",
    "issue runs",
    "issue pull-requests",
    "issue comment list",
    "issue comment add",
    "issue metadata get",
    "issue metadata list",
    "issue metadata set",
    "issue status",
    "issue assign",
    "issue timeline",
];

/// The policy of the agent of project `station`: its files, commands and the project's `stack`
/// commands. The station id is the project's name; it names the agent's install directory.
#[must_use]
pub fn agent_policy(station: &str, stack: &StackCommands) -> RolePolicy {
    let mut commands: Vec<String> = COMMANDS.map(str::to_owned).into();
    commands.extend(stack.names().iter().cloned());
    RolePolicy {
        role: station.to_owned(),
        write: vec!["**".to_owned()],
        deny_write: DENY_WRITE.map(str::to_owned).into(),
        commands,
        multica: MULTICA.map(str::to_owned).into(),
        network: false,
        git_scope: None,
        gh: None,
        turn_meter: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_writes_the_repository_but_not_the_files_that_gate_the_work() {
        let policy = agent_policy("shop", &StackCommands::default());
        assert_eq!(policy.role, "shop");
        assert_eq!(policy.write, ["**"]);
        for gate in [
            ".github/**",
            "Makefile",
            "deny.toml",
            "rust-toolchain.toml",
            ".cargo/**",
            "scripts/**",
            "package.json",
            "apps/desktop/src-tauri/deny.toml",
        ] {
            assert!(policy.deny_write.iter().any(|g| g == gate), "{gate}");
        }
        assert!(!policy.network);
    }

    #[test]
    fn the_agent_cannot_edit_the_project_rules_but_writes_its_own_specs_adrs_and_contracts() {
        let policy = agent_policy("shop", &StackCommands::default());
        assert!(policy.deny_write.iter().any(|g| g == ".fogon/scope.md"));
        for open in [".fogon/specs/**", ".fogon/adr/**", ".fogon/contracts/**"] {
            assert!(!policy.deny_write.iter().any(|g| g == open), "{open}");
        }
    }

    #[test]
    fn commands_are_the_union_of_developer_and_qa_plus_the_stack() {
        let policy = agent_policy("shop", &StackCommands::new(vec!["cargo".to_owned()]));
        for program in [
            "multica",
            "git",
            "gh",
            "docker",
            "make",
            "fogon qa run",
            "cargo",
        ] {
            assert!(policy.commands.iter().any(|c| c == program), "{program}");
        }
        assert_eq!(policy.gh, None, "gh is unrestricted, as for the Developer");
        assert!(policy.multica.iter().any(|c| c == "issue comment add"));
    }
}
