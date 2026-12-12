//! What an agent may do: the command lists and the rules the human allowed.

use crate::shared::domain::{ProgramClass, classify_program, is_program_name};

/// Where a role's `git` may reach.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GitScope {
    /// Only the role's working directory, with a subcommand allow-list and no writes to a remote.
    Workdir,
}

impl GitScope {
    /// Reads the value of the `git_scope` key; only `workdir` exists.
    ///
    /// # Errors
    /// The value, when it is not `workdir`.
    pub fn parse(value: &str) -> Result<Self, String> {
        match value {
            "workdir" => Ok(Self::Workdir),
            other => Err(other.to_owned()),
        }
    }

    /// The value as written in `policy.json`.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Workdir => "workdir",
        }
    }
}

/// A list of two-word `gh` subcommands (`pr view`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GhCommands(Vec<String>);

impl GhCommands {
    /// Validates entries: each is exactly two lowercase words separated by one space.
    ///
    /// # Errors
    /// The first entry that is not.
    pub fn parse(entries: &[String]) -> Result<Self, String> {
        let mut names: Vec<String> = Vec::new();
        for entry in entries {
            let words: Vec<&str> = entry.split(' ').collect();
            let two_words = words.len() == 2
                && words.iter().all(|word| {
                    word.starts_with(|c: char| c.is_ascii_lowercase())
                        && word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
                });
            if !two_words {
                return Err(entry.clone());
            }
            if !names.contains(entry) {
                names.push(entry.clone());
            }
        }
        Ok(Self(names))
    }

    /// A list, in order, trusted.
    #[must_use]
    pub fn new(names: Vec<String>) -> Self {
        Self(names)
    }

    /// The entries, in order.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.0
    }
}

/// The project's toolchain commands (`node`, `cargo`, ...), added to the roles that ask for them.
///
/// [`StackCommands::parse`] validates what a person typed; [`StackCommands::new`] trusts its caller.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackCommands(Vec<String>);

/// Commands a stack list may never grant: the guard's forbidden commands, shells and `doas`
/// (`fogon` is refused separately).
const NOT_ALLOWED: [&str; 37] = [
    "sudo",
    "su",
    "eval",
    "exec",
    "source",
    ".",
    "env",
    "printenv",
    "export",
    "declare",
    "set",
    "typeset",
    "sh",
    "bash",
    "zsh",
    "dash",
    "ksh",
    "fish",
    "csh",
    "tcsh",
    // Launchers: they run another command the guard cannot read (FOGO-79, L1).
    "xargs",
    "nohup",
    "nice",
    "timeout",
    "gtimeout",
    "time",
    "command",
    "builtin",
    "stdbuf",
    "watch",
    "parallel",
    "script",
    "unbuffer",
    "setsid",
    "caffeinate",
    "chroot",
    "flock",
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

/// One entry of an agent's `allow` list in `factory.yaml` (D59, "Always allow"): exactly the
/// program an approval card was about, never a glob.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllowRule {
    /// A program (`pnpm`), as the guard names it.
    Command(String),
}

impl AllowRule {
    /// The rule as `command pnpm`.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::Command(program) => format!("command {program}"),
        }
    }

    /// Re-checks the rule against the lists the guard and the approval cards share (CISO F2): a
    /// program must be a plain name that is not forbidden, an interpreter or hard-denied (with or
    /// without a trailing version).
    ///
    /// # Errors
    /// Why the rule can never be allowed.
    pub fn check(&self) -> Result<(), &'static str> {
        match self {
            Self::Command(program) => match classify_program(program) {
                ProgramClass::Allowable { .. } => Ok(()),
                ProgramClass::Never if !is_program_name(program) => Err("not a program name"),
                ProgramClass::Never => {
                    Err("never allowed: it runs code, reaches the network or changes the machine")
                }
            },
        }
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

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn git_scope_is_only_workdir_and_gh_entries_are_two_words() {
        assert_eq!(GitScope::parse("workdir"), Ok(GitScope::Workdir));
        assert_eq!(GitScope::parse("any"), Err("any".to_owned()));
        let ok = GhCommands::parse(&strings(&["pr view", "run list", "pr view"]));
        assert_eq!(
            ok.map(|g| g.names().to_vec()),
            Ok(strings(&["pr view", "run list"]))
        );
        for bad in ["pr", "pr view x", "Pr view", "", "pr  view"] {
            assert_eq!(
                GhCommands::parse(&strings(&[bad])),
                Err(bad.to_owned()),
                "{bad}"
            );
        }
    }

    #[test]
    fn stack_list_refuses_launchers() {
        for bad in [
            "xargs",
            "nohup",
            "nice",
            "timeout",
            "gtimeout",
            "time",
            "command",
            "builtin",
            "stdbuf",
            "watch",
            "parallel",
            "script",
            "unbuffer",
            "setsid",
            "caffeinate",
            "chroot",
            "flock",
        ] {
            assert_eq!(
                StackCommands::parse(&format!("cargo,{bad}")),
                Err(StackCommandsError::NotAllowed(bad.to_owned())),
                "{bad}"
            );
        }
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
