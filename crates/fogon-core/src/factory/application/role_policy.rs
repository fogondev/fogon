use crate::factory::domain::{Role, RolePermissions, StackCommands};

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
    fn stack_commands_are_left_out_when_not_asked_for() {
        let policy = role_policy(Role::Ciso, &permissions(false), &stack());
        assert_eq!(policy.commands, ["git"]);
    }
}
