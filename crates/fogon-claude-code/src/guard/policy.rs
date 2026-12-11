//! The policy file the guard enforces (`policy.json`).

use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use super::Blocked;

/// Largest policy file accepted, in bytes.
const MAX_POLICY_BYTES: u64 = 64 * 1024;

/// What one project agent may do. Every key is required and unknown keys are refused, except the `multica` list that policies written
/// before the orchestrator of Fogón carry: it is read and ignored (the CLI it allowed is gone).
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub(super) station: String,
    pub(super) write: Vec<String>,
    pub(super) deny_write: Vec<String>,
    pub(super) commands: Vec<String>,
    /// Read and ignored: the old list of the `multica` CLI.
    #[serde(default, rename = "multica")]
    #[allow(dead_code)] // kept so a policy written before the own orchestrator still loads
    pub(super) legacy_commands: Vec<String>,
    pub(super) network: bool,
    /// `workdir` confines `git` (FOGO-74). Absent: `git` is as it was.
    #[serde(default)]
    pub(super) git_scope: Option<GitScope>,
    /// The two-word `gh` subcommands the agent may run. Absent: `gh` is as it was.
    #[serde(default)]
    pub(super) gh: Option<Vec<String>>,
    /// D83: the agent runs in its sandbox microVM (D82), so any command may run; the write,
    /// credential, git and GitHub rules still apply. Absent: the allow-lists apply.
    #[serde(default)]
    pub(super) open_commands: bool,
}

/// The only value of `git_scope`.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum GitScope {
    Workdir,
}

/// Reads the policy through a bounded reader.
pub(super) fn load(path: Option<&Path>) -> Result<Policy, Blocked> {
    let file = path
        .and_then(|path| std::fs::File::open(path).ok())
        .ok_or_else(|| Blocked::new("unreadable policy"))?;
    let mut bytes = Vec::new();
    file.take(MAX_POLICY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Blocked::new("unreadable policy"))?;
    parse(&bytes)
}

/// Reads a policy from its bytes, with the same limits as a file.
pub(super) fn parse(bytes: &[u8]) -> Result<Policy, Blocked> {
    if bytes.len() as u64 > MAX_POLICY_BYTES {
        return Err(Blocked::new("invalid policy"));
    }
    serde_json::from_slice(bytes).map_err(|_| Blocked::new("invalid policy"))
}
