//! The policy file the guard enforces (`policy.json`).

use std::io::Read;
use std::path::Path;

use fogon_core::workflow::domain::transitions::WorkflowPolicy;
use serde::Deserialize;

use super::Blocked;

/// Largest policy file accepted, in bytes.
const MAX_POLICY_BYTES: u64 = 64 * 1024;

/// What one role may do. Every key is required (except `multica`) and unknown keys are refused.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Policy {
    pub(super) role: String,
    pub(super) write: Vec<String>,
    pub(super) deny_write: Vec<String>,
    pub(super) commands: Vec<String>,
    /// The `multica` subcommand paths the role may run. Absent in files written before FOGO-79:
    /// then every `multica` call is refused.
    #[serde(default)]
    pub(super) multica: Vec<String>,
    pub(super) network: bool,
    /// `workdir` confines `git` (FOGO-74). Absent: `git` is as it was.
    #[serde(default)]
    pub(super) git_scope: Option<GitScope>,
    /// The two-word `gh` subcommands the role may run. Absent: `gh` is as it was.
    #[serde(default)]
    pub(super) gh: Option<Vec<String>>,
    /// D83: the role runs in its sandbox microVM (D82), so any command may run; the write,
    /// credential, git and GitHub rules still apply. Absent: the allow-lists apply.
    #[serde(default)]
    pub(super) open_commands: bool,
    /// FOGO-172: the project workflow tables, so a status move is checked against them. Absent:
    /// the rule is off and `issue status` is decided as it always was.
    #[serde(default)]
    pub(super) workflow: Option<WorkflowPolicy>,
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
    let policy: Policy =
        serde_json::from_slice(bytes).map_err(|_| Blocked::new("invalid policy"))?;
    if policy.workflow.as_ref().is_some_and(|w| !w.is_valid()) {
        return Err(Blocked::new("invalid policy"));
    }
    Ok(policy)
}
