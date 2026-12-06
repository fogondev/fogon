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
/// This type only carries the list; the rules that validate a name belong to the installer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StackCommands(Vec<String>);

impl StackCommands {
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
