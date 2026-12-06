//! What a role may do: the parsed `permissions` header of its `ROLE.md`.

/// The `permissions` header of a role document.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RolePermissions {
    /// Globs the role may read. Parsed, but the guard does not use it.
    pub read: Vec<String>,
    /// Globs the role may write.
    pub write: Vec<String>,
    /// Globs the role may never write, even when `write` matches.
    pub deny_write: Vec<String>,
    /// Commands the role may run on top of the safe helpers.
    pub commands: Vec<String>,
    /// Whether the project's stack commands are added to `commands`.
    pub stack_commands: bool,
    /// Whether the network tools are allowed.
    pub network: bool,
}

/// The project's toolchain commands (`node`, `cargo`, ...), added to the roles that ask for them.
///
/// [`StackCommands::parse`] validates what a person typed; [`StackCommands::new`] trusts its caller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackCommands(Vec<String>);

/// Commands a stack list may never grant: the guard's forbidden commands, shells and `doas`
/// (`fogon` is refused separately).
const NOT_ALLOWED: [&str; 20] = [
    "sudo", "su", "eval", "exec", "source", ".", "env", "printenv", "export", "declare", "set",
    "typeset", "sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh",
];

/// Why a stack command list is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StackCommandsError {
    /// The name is not `^[a-z0-9][a-z0-9._+-]{0,31}$`.
    #[error("stack command invalid: {0}")]
    Invalid(String),
    /// The name is a command a role must never be granted.
    #[error("stack command not allowed: {0}")]
    NotAllowed(String),
}

fn is_valid_name(name: &str) -> bool {
    let mut chars = name.chars();
    let first_ok = chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    first_ok
        && name.len() <= 32
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || ".+-".contains(c))
}

impl StackCommands {
    /// Parses a comma-separated list: empty items and duplicates are dropped, order is kept.
    ///
    /// # Errors
    /// [`StackCommandsError`] on the first name that is malformed or not allowed.
    pub fn parse(list: &str) -> Result<Self, StackCommandsError> {
        let mut names: Vec<String> = Vec::new();
        for item in list
            .split(',')
            .map(str::trim)
            .filter(|item| !item.is_empty())
        {
            if !is_valid_name(item) {
                return Err(StackCommandsError::Invalid(item.to_owned()));
            }
            if NOT_ALLOWED.contains(&item) || matches!(item, "doas" | "fogon") {
                return Err(StackCommandsError::NotAllowed(item.to_owned()));
            }
            if !names.iter().any(|name| name == item) {
                names.push(item.to_owned());
            }
        }
        Ok(Self(names))
    }

    /// A list of command names, in order.
    #[must_use]
    pub fn new(names: Vec<String>) -> Self {
        Self(names)
    }

    /// The names, in order.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(list: &str) -> Vec<String> {
        StackCommands::parse(list).map_or_else(|_| Vec::new(), |stack| stack.names().to_vec())
    }

    #[test]
    fn parse_keeps_order_and_drops_empty_items_and_duplicates() {
        assert_eq!(names("node,, npm,node,cargo,"), ["node", "npm", "cargo"]);
        assert_eq!(names("").len(), 0);
    }

    #[test]
    fn parse_refuses_malformed_names() {
        for bad in [
            "Node",
            "-x",
            "a b",
            "a/b",
            "x;y",
            &"a".repeat(33),
            "ü",
            "a_b",
            ".",
        ] {
            assert_eq!(
                StackCommands::parse(bad),
                Err(StackCommandsError::Invalid(bad.to_owned())),
                "{bad}"
            );
        }
        assert_eq!(names(&"a".repeat(32)).len(), 1);
        assert_eq!(names("g++,python3.12,c-x"), ["g++", "python3.12", "c-x"]);
    }

    #[test]
    fn parse_refuses_forbidden_commands_shells_doas_and_fogon() {
        for bad in [
            "sudo", "su", "eval", "exec", "source", "env", "printenv", "export", "declare", "set",
            "typeset", "sh", "bash", "zsh", "dash", "ksh", "fish", "csh", "tcsh", "doas", "fogon",
        ] {
            let error = StackCommands::parse(&format!("node,{bad}"));
            assert_eq!(
                error,
                Err(StackCommandsError::NotAllowed(bad.to_owned())),
                "{bad}"
            );
        }
    }
}
