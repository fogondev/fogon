//! The policy file the guard enforces (`policy.json`).

use std::io::Read;
use std::path::Path;

use serde::Deserialize;

use super::Blocked;

/// Largest policy file accepted, in bytes.
const MAX_POLICY_BYTES: u64 = 64 * 1024;

/// What the guard says of a policy it cannot use. The installer writes every policy, so an old or
/// broken one is fixed by installing again.
const INVALID: &str = "invalid policy, run `fogon permissions install`";

/// What one project agent may do. Every key is required and unknown keys are refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub(super) station: String,
    pub(super) write: Vec<String>,
    pub(super) deny_write: Vec<String>,
    pub(super) commands: Vec<String>,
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
    /// S9: the closed profile of a conversation turn. Absent: the policy is as it was.
    #[serde(default)]
    pub(super) profile: Option<Profile>,
    /// S7: the tools each declared MCP server allows. `fogon`'s tools are never listed here, they
    /// are always open. Absent: no server is declared and every other `mcp__*` call is blocked.
    #[serde(default)]
    pub(super) mcp: std::collections::BTreeMap<String, Vec<String>>,
}

impl Policy {
    /// Whether this is the read-only profile of a conversation turn.
    pub(super) fn is_talk(&self) -> bool {
        matches!(self.profile, Some(Profile::Talk))
    }
}

/// The only value of `profile`.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(super) enum Profile {
    Talk,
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
        return Err(Blocked::new(INVALID));
    }
    serde_json::from_slice(bytes).map_err(|_| Blocked::new(INVALID))
}
