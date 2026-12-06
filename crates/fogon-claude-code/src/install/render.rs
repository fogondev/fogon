//! The files an install writes: `policy.json`, `settings.json` and the manifest `permissions.json`.

use serde::{Deserialize, Serialize};

use fogon_core::factory::application::RolePolicy;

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
    network: bool,
}

/// `policy.json`: what the guard enforces for the role.
pub(super) fn policy_json(policy: &RolePolicy) -> String {
    pretty(&PolicyFile {
        role: &policy.role,
        write: &policy.write,
        deny_write: &policy.deny_write,
        commands: &policy.commands,
        network: policy.network,
    })
}

#[derive(Serialize)]
struct Settings {
    permissions: Permissions,
    hooks: Hooks,
}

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
pub(super) fn settings_json(policy: &RolePolicy, guard: &str, dir: &str) -> String {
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
    })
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
    pub(super) roles: Vec<String>,
}

impl Manifest {
    pub(super) fn to_json(&self) -> String {
        pretty(self)
    }
}
