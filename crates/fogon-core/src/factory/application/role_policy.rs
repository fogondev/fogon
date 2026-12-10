use crate::factory::domain::{GitScope, Role, RolePermissions, StackCommands};

/// What the guard enforces for one role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RolePolicy {
    /// The role id.
    pub role: String,
    /// Globs the role may write.
    pub write: Vec<String>,
    /// Globs the role may never write.
    pub deny_write: Vec<String>,
    /// Allowed commands: the role's own, then the stack commands when it asks for them.
    pub commands: Vec<String>,
    /// The `multica` subcommand paths the role may run.
    pub multica: Vec<String>,
    /// Whether the network tools are allowed.
    pub network: bool,
    /// `git` confined to the working directory (FOGO-74).
    pub git_scope: Option<GitScope>,
    /// The `gh` subcommands the role may run; `None` leaves `gh` unrestricted.
    pub gh: Option<Vec<String>>,
    /// Whether the install adds the turn meter hook (E-002); off in every role of today.
    pub turn_meter: bool,
}

/// Builds the policy of a role from its permissions and the project's stack commands.
#[must_use]
pub fn role_policy(role: Role, permissions: &RolePermissions, stack: &StackCommands) -> RolePolicy {
    let mut commands = permissions.commands.clone();
    if permissions.stack_commands {
        commands.extend(stack.names().iter().cloned());
    }
    RolePolicy {
        role: role.id().to_owned(),
        write: permissions.write.clone(),
        deny_write: permissions.deny_write.clone(),
        commands,
        multica: permissions.multica.names().to_vec(),
        network: permissions.network,
        git_scope: permissions.git_scope,
        gh: permissions.gh.as_ref().map(|gh| gh.names().to_vec()),
        turn_meter: permissions.turn_meter,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::factory::domain::MulticaCommands;

    fn permissions(stack_commands: bool) -> RolePermissions {
        RolePermissions {
            write: vec!["src/**".to_owned()],
            deny_write: vec!["Makefile".to_owned()],
            commands: vec!["git".to_owned()],
            stack_commands,
            ..RolePermissions::default()
        }
    }

    fn stack() -> StackCommands {
        StackCommands::new(vec!["node".to_owned(), "npm".to_owned()])
    }

    #[test]
    fn stack_commands_follow_the_role_commands_when_asked_for() {
        let policy = role_policy(Role::Developer, &permissions(true), &stack());
        assert_eq!(policy.role, "developer");
        assert_eq!(policy.commands, ["git", "node", "npm"]);
        assert_eq!(policy.write, ["src/**"]);
        assert_eq!(policy.deny_write, ["Makefile"]);
        assert!(!policy.network);
    }

    #[test]
    fn the_multica_list_is_copied_and_stack_commands_do_not_touch_it() {
        let mut permissions = permissions(true);
        permissions.multica = MulticaCommands::new(vec!["issue get".to_owned()]);
        let policy = role_policy(Role::Developer, &permissions, &stack());
        assert_eq!(policy.multica, ["issue get"]);
    }

    #[test]
    fn git_scope_and_gh_are_copied() {
        let mut with_keys = permissions(false);
        with_keys.git_scope = Some(GitScope::Workdir);
        with_keys.gh = Some(crate::factory::domain::GhCommands::new(vec![
            "pr view".to_owned(),
        ]));
        let policy = role_policy(Role::Developer, &with_keys, &stack());
        assert_eq!(policy.git_scope, Some(GitScope::Workdir));
        assert_eq!(policy.gh, Some(vec!["pr view".to_owned()]));
        let plain = role_policy(Role::Ciso, &permissions(false), &stack());
        assert_eq!((plain.git_scope, plain.gh), (None, None));
    }

    #[test]
    fn stack_commands_are_left_out_when_not_asked_for() {
        let policy = role_policy(Role::Ciso, &permissions(false), &stack());
        assert_eq!(policy.commands, ["git"]);
    }
}
