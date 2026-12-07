//! The files an install writes: `policy.json`, `settings.json` and the manifest `permissions.json`.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use fogon_core::factory::application::{McpSettings, RolePolicy};
use fogon_core::factory::domain::GitScope;

/// Version of the manifest format.
pub(super) const MANIFEST_FORMAT: u32 = 1;

/// Deny rules every role gets.
const ALWAYS_DENIED: [&str; 3] = [
    "Bash(sudo:*)",
    "Bash(gh pr merge:*)",
    "Bash(git push --force:*)",
];

fn pretty<T: Serialize>(value: &T) -> String {
    let mut text = serde_json::to_string_pretty(value).unwrap_or_default();
    text.push('\n');
    text
}

#[derive(Serialize)]
struct PolicyFile<'a> {
    role: &'a str,
    write: &'a [String],
    deny_write: &'a [String],
    commands: &'a [String],
    multica: &'a [String],
    network: bool,
    /// Written only for a role that has the key, so the other policies do not change (FOGO-74).
    #[serde(skip_serializing_if = "Option::is_none")]
    git_scope: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gh: Option<&'a [String]>,
}

/// `policy.json`: what the guard enforces for the role.
pub(super) fn policy_json(policy: &RolePolicy) -> String {
    pretty(&PolicyFile {
        role: &policy.role,
        write: &policy.write,
        deny_write: &policy.deny_write,
        commands: &policy.commands,
        multica: &policy.multica,
        network: policy.network,
        git_scope: policy.git_scope.map(GitScope::as_str),
        gh: policy.gh.as_deref(),
    })
}

#[derive(Serialize)]
struct Settings {
    permissions: Permissions,
    hooks: Hooks,
    env: BTreeMap<&'static str, &'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attribution: Option<Attribution>,
}

/// E1 (FOGO-79): git configuration pinned at command-line scope for every command of the session.
/// It outranks a repository's own `config`, so a crafted bare repository cannot start a
/// `core.fsmonitor` or pager command, and git never discovers a bare repository by itself.
const GIT_ENV: [(&str, &str); 9] = [
    ("GIT_CONFIG_COUNT", "4"),
    ("GIT_CONFIG_KEY_0", "safe.bareRepository"),
    ("GIT_CONFIG_VALUE_0", "explicit"),
    ("GIT_CONFIG_KEY_1", "core.fsmonitor"),
    ("GIT_CONFIG_VALUE_1", "false"),
    ("GIT_CONFIG_KEY_2", "protocol.ext.allow"),
    ("GIT_CONFIG_VALUE_2", "never"),
    ("GIT_CONFIG_KEY_3", "core.pager"),
    ("GIT_CONFIG_VALUE_3", "cat"),
];

/// Claude Code's `attribution` setting (it replaces the deprecated `includeCoAuthoredBy`).
/// The texts are fixed here: `factory.yaml` can only turn them on or off (D49).
#[derive(Serialize)]
struct Attribution {
    commit: &'static str,
    pr: &'static str,
}

const FOGON_ATTRIBUTION: Attribution = Attribution {
    // These texts replace Claude Code's own default, so Claude's credit is repeated here.
    commit: "Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>\nCo-Authored-By: Claude <noreply@anthropic.com>",
    pr: "Built with [Fogón](https://fogon.dev) · 🤖 Generated with [Claude Code](https://claude.com/claude-code)",
};

#[derive(Serialize)]
struct Permissions {
    deny: Vec<String>,
}

#[derive(Serialize)]
struct Hooks {
    #[serde(rename = "PreToolUse")]
    pre_tool_use: Vec<Matcher>,
}

#[derive(Serialize)]
struct Matcher {
    matcher: &'static str,
    hooks: Vec<Hook>,
}

#[derive(Serialize)]
struct Hook {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
}

/// The command Claude Code runs before every tool call of the role.
pub(super) fn hook_command(guard: &str, dir: &str, role: &str) -> String {
    format!("{guard} guard --policy {dir}/roles/{role}/policy.json")
}

/// `settings.json` of the role's `CLAUDE_CONFIG_DIR`: deny rules and the guard hook.
pub(super) fn settings_json(
    policy: &RolePolicy,
    guard: &str,
    dir: &str,
    attribution: bool,
) -> String {
    let mut deny: Vec<String> = ALWAYS_DENIED
        .iter()
        .map(|rule| (*rule).to_owned())
        .collect();
    deny.push(format!("Read(/{dir}/claude-oauth-token)"));
    deny.push(format!("Read(/{dir}/github-token)"));
    deny.push("Read(~/.multica/**)".to_owned());
    deny.push("Read(~/.ssh/**)".to_owned());
    for glob in &policy.deny_write {
        deny.push(format!("Edit({glob})"));
        deny.push(format!("Write({glob})"));
    }
    if !policy.network {
        deny.push("WebFetch".to_owned());
        deny.push("WebSearch".to_owned());
    }
    pretty(&Settings {
        permissions: Permissions { deny },
        hooks: Hooks {
            pre_tool_use: vec![Matcher {
                matcher: "*",
                hooks: vec![Hook {
                    kind: "command",
                    command: hook_command(guard, dir, &policy.role),
                }],
            }],
        },
        env: GIT_ENV.into_iter().collect(),
        attribution: attribution.then_some(FOGON_ATTRIBUTION),
    })
}

/// `mcp.json` of a role: starts `fogon-mcp serve` with the role, agent and memory path the agent
/// cannot choose (ADR 0010). Passed to the provider CLI with `--mcp-config`.
pub(super) fn mcp_json(role: &str, agent: &str, mcp: &McpSettings) -> String {
    let args = [
        "serve".to_owned(),
        "--role".to_owned(),
        role.to_owned(),
        "--agent".to_owned(),
        agent.to_owned(),
        "--memory".to_owned(),
        mcp.memory.display().to_string(),
    ];
    pretty(&serde_json::json!({
        "mcpServers": { "fogon-memory": {
            "command": mcp.server.display().to_string(),
            "args": args,
        } }
    }))
}

/// The memory settings of an install, as recorded in the manifest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct McpRecord {
    pub(super) server: String,
    pub(super) memory: String,
    pub(super) agents: BTreeMap<String, String>,
}

/// `permissions.json`: the inputs of an install, so `check` can regenerate the same files.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Manifest {
    pub(super) format: u32,
    pub(super) fogon_version: String,
    pub(super) guard: String,
    pub(super) dir: String,
    pub(super) stack_commands: Vec<String>,
    pub(super) allow_group_writable_guard: bool,
    /// Absent in manifests written before attribution existed: those installs had none.
    #[serde(default)]
    pub(super) attribution: bool,
    pub(super) roles: Vec<String>,
    /// Absent in manifests written before the memory server: those installs had no `mcp.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mcp: Option<McpRecord>,
}

impl Manifest {
    pub(super) fn to_json(&self) -> String {
        pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(git_scope: Option<GitScope>, gh: Option<Vec<String>>) -> RolePolicy {
        RolePolicy {
            role: "qa".to_owned(),
            write: Vec::new(),
            deny_write: Vec::new(),
            commands: Vec::new(),
            multica: Vec::new(),
            network: false,
            git_scope,
            gh,
        }
    }

    /// FOGO-74, AC 34: both keys are written when the role has them and only then.
    #[test]
    fn policy_json_writes_git_scope_and_gh_only_for_a_role_that_has_them() {
        let with = policy(Some(GitScope::Workdir), Some(vec!["pr view".to_owned()]));
        let text = policy_json(&with);
        assert!(text.contains("\"git_scope\": \"workdir\""), "{text}");
        assert!(text.contains("\"pr view\""), "{text}");
        let without = policy_json(&policy(None, None));
        assert!(!without.contains("git_scope") && !without.contains("\"gh\""));
    }
}
