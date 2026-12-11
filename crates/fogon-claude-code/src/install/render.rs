//! The files an install writes: `policy.json`, `settings.json` and the manifest `permissions.json`.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

use fogon_core::factory::application::{AgentPolicy, InstallOptions, McpSettings};
use fogon_core::factory::domain::GitScope;

/// Version of the manifest format.
pub(super) const MANIFEST_FORMAT: u32 = 2;

/// Deny rules every agent gets.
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
    station: &'a str,
    write: &'a [String],
    deny_write: &'a [String],
    commands: &'a [String],
    multica: &'a [String],
    network: bool,
    /// Written only for an agent that has the key, so the other policies do not change (FOGO-74).
    #[serde(skip_serializing_if = "Option::is_none")]
    git_scope: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gh: Option<&'a [String]>,
    /// D83: written only when on, so the policies of other installs do not change.
    #[serde(skip_serializing_if = "is_off")]
    open_commands: bool,
}

/// `policy.json`: what the guard enforces for the agent.
pub(super) fn policy_json(policy: &AgentPolicy, open_commands: bool) -> String {
    pretty(&PolicyFile {
        station: &policy.station,
        write: &policy.write,
        deny_write: &policy.deny_write,
        commands: &policy.commands,
        multica: &policy.multica,
        network: policy.network,
        git_scope: policy.git_scope.map(GitScope::as_str),
        gh: policy.gh.as_deref(),
        open_commands,
    })
}

#[derive(Serialize)]
struct Settings {
    permissions: Permissions,
    hooks: Hooks,
    sandbox: Sandbox,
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

/// D68 (security review G1 and H1-H3 on FOGO-116): Claude Code's OS sandbox around every Bash command and
/// the processes it starts, `multica` included. The guard sees tool calls; the sandbox confines
/// the code an agent runs (`make test`, a pull request's build), which shares the OS user that owns
/// Brasa's database and Multica's task file. MCP servers and hooks run outside it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sandbox {
    enabled: bool,
    /// Never start an agent without it.
    fail_if_unavailable: bool,
    /// A blocked command is never retried outside the sandbox.
    allow_unsandboxed_commands: bool,
    filesystem: SandboxFilesystem,
    network: SandboxNetwork,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SandboxFilesystem {
    /// Writable beyond the working directory and the run's own `TMPDIR`: the shared download
    /// caches of the toolchains. Never `~/.cargo/bin` or anything under `~/.fogon`.
    allow_write: Vec<&'static str>,
    /// `multica` reads its run's token and server from the environment, not `~/.multica`.
    deny_read: [&'static str; 5],
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SandboxNetwork {
    allowed_domains: Vec<String>,
    /// Unlisted hosts fail even in `bypassPermissions`.
    strict_allowlist: bool,
    /// macOS certificate checks: without them Go tools such as `gh` and `multica` fail TLS.
    allow_mach_lookup: [&'static str; 2],
    allow_unix_sockets: Vec<&'static str>,
}

/// Hosts every agent's tools need: GitHub, crates.io and npm.
const ALLOWED_DOMAINS: [&str; 9] = [
    "github.com",
    "api.github.com",
    "codeload.github.com",
    "objects.githubusercontent.com",
    // Where `gh run view --log` reads CI logs from; without it no agent can see why CI failed.
    "results-receiver.actions.githubusercontent.com",
    "index.crates.io",
    "static.crates.io",
    "crates.io",
    "registry.npmjs.org",
];
/// The shared compilation cache; its server runs in its own sandbox.
const SCCACHE_SOCKET: &str = "~/.fogon/run/sccache.sock";
/// The agent user's Docker engine (colima, sharing only the workspaces).
const DOCKER_SOCKET: &str = "~/.colima/default/docker.sock";

/// `os_sandbox` is false only for the eval container (D75): Claude Code's OS sandbox needs user
/// namespaces, which that container forbids on purpose, and the container itself is the boundary.
/// Only `enabled` and `failIfUnavailable` change; every other field stays as D68 renders it.
fn sandbox(policy: &AgentPolicy, options: &InstallOptions, os_sandbox: bool) -> Sandbox {
    let orchestrator_host = options.orchestrator_host.as_deref();
    let mut allowed_domains: Vec<String> = ALLOWED_DOMAINS.map(str::to_owned).into();
    allowed_domains.extend(orchestrator_host.map(str::to_owned));
    let mut allow_unix_sockets = vec![SCCACHE_SOCKET];
    // security review H2: the engine reaches any network and every checkout, so only agents that run docker.
    if policy.commands.iter().any(|command| command == "docker") {
        allow_unix_sockets.push(DOCKER_SOCKET);
    }
    let allow_write = vec!["~/.cargo/registry", "~/.cargo/git", "~/.npm"];
    Sandbox {
        enabled: os_sandbox,
        fail_if_unavailable: os_sandbox,
        allow_unsandboxed_commands: false,
        filesystem: SandboxFilesystem {
            allow_write,
            // security review B2 (FOGO-138) and N3 (FOGO-139): fogond's bearer token, and the directory
            // where it is staged, stay out of every agent's reach.
            deny_read: [
                "~/.fogon/brasa",
                "~/.fogon/fogond",
                "~/.fogon/fogond.json",
                "~/.multica",
                "~/.ssh",
            ],
        },
        network: SandboxNetwork {
            allowed_domains,
            strict_allowlist: true,
            allow_mach_lookup: ["com.apple.trustd.agent", "com.apple.trustd"],
            allow_unix_sockets,
        },
    }
}

#[derive(Serialize)]
struct Permissions {
    deny: Vec<String>,
}

#[derive(Serialize)]
struct Hooks {
    #[serde(rename = "PreToolUse")]
    pre_tool_use: Vec<Matcher>,
    /// E-002: the turn meter, only for an agent whose policy turns the toggle on.
    #[serde(rename = "PostToolUse", skip_serializing_if = "Vec::is_empty")]
    post_tool_use: Vec<Matcher>,
}

#[derive(Serialize)]
struct Matcher {
    #[serde(skip_serializing_if = "Option::is_none")]
    matcher: Option<&'static str>,
    hooks: Vec<Hook>,
}

#[derive(Serialize)]
struct Hook {
    #[serde(rename = "type")]
    kind: &'static str,
    command: String,
    /// Seconds; Claude Code's default when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    timeout: Option<u32>,
}

/// The turn meter hook (E-002): after every tool call Claude Code runs `fogon turn-meter`, which
/// adds one line of context. A few files and no network: seconds at most, and it never fails.
const TURN_METER_TIMEOUT_SECONDS: u32 = 30;

/// The `PostToolUse` hooks of an agent: the turn meter when its toggle is on, else none. The
/// limits of the agent's profile travel in the command, so the hook needs no file to read them.
fn post_tool_use_hooks(policy: &AgentPolicy, guard: &str) -> Vec<Matcher> {
    let mut matchers = Vec::new();
    if !policy.turn_meter {
        return matchers;
    }
    let mut command = format!("{} turn-meter", sh_word(guard));
    if let Some(limits) = policy.limits {
        if let Some(tokens) = limits.tokens {
            command = format!("{command} --tokens {tokens}");
        }
        if let Some(minutes) = limits.minutes {
            command = format!("{command} --minutes {minutes}");
        }
    }
    matchers.push(Matcher {
        matcher: Some("*"),
        hooks: vec![Hook {
            kind: "command",
            command,
            timeout: Some(TURN_METER_TIMEOUT_SECONDS),
        }],
    });
    matchers
}

/// `text` as one shell word: as is when it has only safe characters, else single-quoted.
pub(crate) fn sh_word(text: &str) -> String {
    let safe = !text.is_empty()
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-:=@%+".contains(c));
    if safe {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// The guard hook of a run (D59, D80): a shell command that fails closed. Claude Code treats any
/// exit code but 2 as non-blocking, so a guard that is missing (exit 127) would let every tool
/// run; the command exits 2 itself when the program is not executable. Every path is quoted.
pub(crate) fn guard_hook_command(program: &str, policy_path: &str) -> String {
    let program = format!("'{}'", program.replace('\'', "'\\''"));
    let policy = format!("'{}'", policy_path.replace('\'', "'\\''"));
    format!(
        "[ -x {program} ] || {{ echo 'fogon guard missing' >&2; exit 2; }}; exec {program} guard --policy {policy}"
    )
}

/// The command Claude Code runs before every tool call of the agent of `station`.
pub(super) fn hook_command(guard: &str, dir: &str, station: &str) -> String {
    format!("{guard} guard --policy {dir}/stations/{station}/policy.json")
}

/// Claude Code deny rules for an agent's `deny_write` globs (FOGO-176).
///
/// A `deny_write` glob is relative to the repository root. Claude Code reads a rule without a `/`
/// gitignore-style, at any depth, so `Edit(package.json)` would also refuse
/// `apps/desktop/package.json`. The `*/` prefix anchors the rule one level below the session's
/// working directory, and (D70) Multica starts the session in the run directory with each checkout
/// directly inside it, so `*/g` means "`g` at the root of every checkout". It also makes the OS
/// sandbox fence subprocess writes there. If that layout changes, this anchor must change in the
/// same pull request. Only `Edit(...)` is known to take effect; `Write(...)` is kept for safety.
fn deny_write_rules(globs: &[String]) -> Vec<String> {
    globs
        .iter()
        .flat_map(|glob| [format!("Edit(*/{glob})"), format!("Write(*/{glob})")])
        .collect()
}

/// `settings.json` of the agent's `CLAUDE_CONFIG_DIR`: deny rules, the guard, the turn hooks
/// (clone, and the context pack when the install has memory) and the sandbox. Of `options` it
/// reads the attribution, the orchestrator host and the repositories. `os_sandbox` is false only
/// for the eval container (see [`sandbox`]).
pub(super) fn settings_json(
    policy: &AgentPolicy,
    guard: &str,
    (dir, os_sandbox): (&str, bool),
    options: &InstallOptions,
) -> String {
    let mut deny: Vec<String> = ALWAYS_DENIED
        .iter()
        .map(|rule| (*rule).to_owned())
        .collect();
    deny.push(format!("Read(/{dir}/claude-oauth-token)"));
    deny.push(format!("Read(/{dir}/github-token)"));
    // El instalador sirve al camino Multica vivo hasta R8: su token sigue protegido.
    deny.push("Read(~/.multica/**)".to_owned());
    deny.push("Read(~/.ssh/**)".to_owned());
    deny.extend(deny_write_rules(&policy.deny_write));
    if !policy.network {
        deny.push("WebFetch".to_owned());
        deny.push("WebSearch".to_owned());
    }
    pretty(&Settings {
        permissions: Permissions { deny },
        hooks: Hooks {
            pre_tool_use: vec![Matcher {
                matcher: Some("*"),
                hooks: vec![Hook {
                    kind: "command",
                    command: hook_command(guard, dir, &policy.station),
                    timeout: None,
                }],
            }],
            post_tool_use: post_tool_use_hooks(policy, guard),
        },
        sandbox: sandbox(policy, options, os_sandbox),
        env: GIT_ENV.into_iter().collect(),
        attribution: options.attribution.then_some(FOGON_ATTRIBUTION),
    })
}

/// The MCP configuration of an agent: the server `fogon-mcp serve`, which relays the work and
/// memory tools to the runtime's gateway. It takes no flag: the run's gateway and secret come
/// from the environment the runtime gives the agent. Passed to the provider CLI inline.
pub(crate) fn agent_mcp_json(server: &str) -> String {
    pretty(&serde_json::json!({
        "mcpServers": { "fogon": {
            "command": server,
            "args": ["serve"],
        } }
    }))
}

/// `mcp.json` of an installed agent.
pub(super) fn mcp_json(mcp: &McpSettings) -> String {
    agent_mcp_json(&mcp.server.display().to_string())
}

/// The settings a run passes inline to the provider (`--settings`): the guard before every tool
/// call and the turn meter after it, with the deny rules of the policy. Nothing else: the clone
/// and the memory pack come from the runtime and the orchestrator, and the skill loads from the
/// stream, so no other hook exists.
pub(crate) fn run_settings_json(policy: &AgentPolicy, guard: &str, policy_path: &str) -> String {
    let mut deny: Vec<String> = ALWAYS_DENIED
        .iter()
        .map(|rule| (*rule).to_owned())
        .collect();
    deny.push("Read(~/.ssh/**)".to_owned());
    deny.extend(deny_write_rules(&policy.deny_write));
    if !policy.network {
        deny.push("WebFetch".to_owned());
        deny.push("WebSearch".to_owned());
    }
    pretty(&serde_json::json!({
        "permissions": { "deny": deny },
        "hooks": {
            "PreToolUse": [{
                "matcher": "*",
                "hooks": [{"type": "command", "command": guard_hook_command(guard, policy_path)}],
            }],
            "PostToolUse": post_tool_use_hooks(policy, guard).iter().map(|m| serde_json::json!({
                "matcher": m.matcher,
                "hooks": m.hooks.iter().map(|h| serde_json::json!({"type": h.kind, "command": h.command, "timeout": h.timeout})).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
        },
    }))
}

/// The policy file a run's guard reads.
pub(crate) fn run_policy_json(policy: &AgentPolicy, open_commands: bool) -> String {
    policy_json(policy, open_commands)
}

/// The memory settings of an install, as recorded in the manifest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct McpRecord {
    pub(super) server: String,
    pub(super) memory: String,
    /// The state database of the problem reports (D103). Absent in manifests written before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) state: Option<String>,
    /// The project of each station (D105).
    pub(super) projects: BTreeMap<String, String>,
}

/// One project's agent as the manifest records it (D105): its station and the repositories its
/// hook clones.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ProjectAgentRecord {
    pub(super) station: String,
    #[serde(default)]
    pub(super) repos: Vec<String>,
    /// The limits of a run the turn meter shows against (D103).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) limits: Option<LimitsRecord>,
}

/// The `limits` of a project's agent in the manifest.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LimitsRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) tokens: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) minutes: Option<u64>,
}

/// `permissions.json`: the inputs of an install, so `check` can regenerate the same files.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent install switches, recorded one by one"
)]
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
    pub(super) stations: Vec<String>,
    /// Absent in manifests written before the memory server: those installs had no `mcp.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mcp: Option<McpRecord>,
    /// Absent in manifests written before the sandbox let `multica` reach its server (D68).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) orchestrator_host: Option<String>,
    /// Written only when off (D82, a microVM per agent); absent means on, as every install before.
    #[serde(default = "os_sandbox_on", skip_serializing_if = "is_on")]
    pub(super) os_sandbox: bool,
    /// Written only when on (D83, a microVM per agent); absent means the allow-lists apply.
    #[serde(default, skip_serializing_if = "is_off")]
    pub(super) open_commands: bool,
    /// Written only when some agent was allowed something from an approval card (D59), by station.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) allow: BTreeMap<String, Vec<AllowRecord>>,
    /// The project agents of the install (D105): station and the repositories its hook clones.
    pub(super) project_agents: Vec<ProjectAgentRecord>,
}

/// One allowed rule as the manifest records it: exactly one of the two keys.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AllowRecord {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) multica: Option<String>,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_off(value: &bool) -> bool {
    !*value
}

const fn os_sandbox_on() -> bool {
    true
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if signature"
)]
const fn is_on(value: &bool) -> bool {
    *value
}

impl Manifest {
    pub(super) fn to_json(&self) -> String {
        pretty(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fogon_core::factory::domain::Limits;

    fn policy(git_scope: Option<GitScope>, gh: Option<Vec<String>>) -> AgentPolicy {
        AgentPolicy {
            station: "fogon".to_owned(),
            write: Vec::new(),
            deny_write: Vec::new(),
            commands: Vec::new(),
            multica: Vec::new(),
            network: false,
            git_scope,
            gh,
            turn_meter: false,
            limits: None,
        }
    }

    /// FOGO-176, AC 4: every glob renders as `*/glob`, anchored at the checkout root. Assumes the D70
    /// layout: the session starts in the run directory and each checkout is directly inside it.
    #[test]
    fn deny_write_rules_are_anchored_one_level_below_the_session_directory() {
        let globs = vec!["package.json".to_owned(), ".github/**".to_owned()];
        assert_eq!(
            deny_write_rules(&globs),
            [
                "Edit(*/package.json)",
                "Write(*/package.json)",
                "Edit(*/.github/**)",
                "Write(*/.github/**)"
            ]
        );
    }

    /// FOGO-74, AC 34: both keys are written when the agent has them and only then.
    #[test]
    fn policy_json_writes_git_scope_and_gh_only_for_an_agent_that_has_them() {
        let with = policy(Some(GitScope::Workdir), Some(vec!["pr view".to_owned()]));
        let text = policy_json(&with, false);
        assert!(text.contains("\"git_scope\": \"workdir\""), "{text}");
        assert!(text.contains("\"pr view\""), "{text}");
        let without = policy_json(&policy(None, None), false);
        assert!(!without.contains("git_scope") && !without.contains("\"gh\""));
        assert!(!without.contains("open_commands"));
    }

    fn settings(turn_meter: bool) -> String {
        let mut policy = policy(None, None);
        policy.turn_meter = turn_meter;
        let options = InstallOptions {
            project_agents: Vec::new(),
            os_sandbox: true,
            open_commands: false,
            dir: "/home/x/.fogon".into(),
            guard: "/opt/fogon/bin/fogon".into(),
            stack_commands: fogon_core::factory::domain::StackCommands::default(),
            allow_group_writable_guard: false,
            attribution: false,
            mcp: None,
            orchestrator_host: None,
            allow: std::collections::BTreeMap::new(),
        };
        settings_json(
            &policy,
            "/opt/fogon/bin/fogon",
            ("/home/x/.fogon", true),
            &options,
        )
    }

    /// E-002: with the toggle off the settings carry no `PostToolUse` at all (they are what they
    /// were before the toggle existed); with it on they gain exactly the meter's hook.
    #[test]
    fn the_turn_meter_adds_exactly_one_post_tool_use_hook_and_off_adds_none() {
        let off = settings(false);
        assert!(
            !off.contains("PostToolUse") && !off.contains("turn-meter"),
            "{off}"
        );
        let mut on: serde_json::Value = serde_json::from_str(&settings(true)).unwrap();
        let hook = on["hooks"]
            .as_object_mut()
            .unwrap()
            .remove("PostToolUse")
            .unwrap();
        assert_eq!(
            hook,
            serde_json::json!([{"matcher": "*", "hooks": [{
                "type": "command",
                "command": "/opt/fogon/bin/fogon turn-meter",
                "timeout": 30
            }]}])
        );
        assert_eq!(on, serde_json::from_str::<serde_json::Value>(&off).unwrap());
    }

    /// D103: the limits of the profile travel in the hook's command.
    #[test]
    fn the_hook_command_carries_the_limits_of_the_profile() {
        let mut policy = policy(None, None);
        policy.turn_meter = true;
        let command = |policy: &AgentPolicy| {
            post_tool_use_hooks(policy, "/opt/fogon/bin/fogon")[0].hooks[0]
                .command
                .clone()
        };
        assert_eq!(command(&policy), "/opt/fogon/bin/fogon turn-meter");
        policy.limits = Some(Limits {
            tokens: Some(400_000),
            minutes: Some(60),
        });
        assert_eq!(
            command(&policy),
            "/opt/fogon/bin/fogon turn-meter --tokens 400000 --minutes 60"
        );
        policy.limits = Some(Limits {
            tokens: None,
            minutes: Some(45),
        });
        assert_eq!(
            command(&policy),
            "/opt/fogon/bin/fogon turn-meter --minutes 45"
        );
    }

    /// D83: `open_commands` is written only when on.
    #[test]
    fn policy_json_writes_open_commands_only_when_on() {
        let text = policy_json(&policy(None, None), true);
        assert!(text.contains("\"open_commands\": true"), "{text}");
    }

    /// The agent's MCP server is `fogon-mcp serve` with no flag: the run's gateway and secret
    /// come from its environment, so no memory path or project travels in the config.
    #[test]
    fn the_mcp_config_starts_fogon_mcp_serve_and_nothing_else() {
        let config: serde_json::Value =
            serde_json::from_str(&agent_mcp_json("/opt/fogon/bin/fogon-mcp")).unwrap();
        assert_eq!(
            config,
            serde_json::json!({"mcpServers": {"fogon": {
                "command": "/opt/fogon/bin/fogon-mcp", "args": ["serve"]
            }}})
        );
    }

    /// A run's settings hold the guard and the turn meter and no other hook: no prompt hook,
    /// no stop hook, no skill hook.
    #[test]
    fn a_runs_settings_have_only_the_guard_and_the_turn_meter() {
        let mut policy = policy(None, None);
        policy.turn_meter = true;
        let text = run_settings_json(&policy, "/opt/fogon/bin/fogon", "/run/policy.json");
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        let hooks = value["hooks"].as_object().unwrap();
        let mut names: Vec<_> = hooks.keys().cloned().collect();
        names.sort();
        assert_eq!(names, ["PostToolUse", "PreToolUse"]);
        assert_eq!(
            hooks["PreToolUse"][0]["hooks"][0]["command"],
            "[ -x '/opt/fogon/bin/fogon' ] || { echo 'fogon guard missing' >&2; exit 2; }; exec '/opt/fogon/bin/fogon' guard --policy '/run/policy.json'"
        );
        assert!(!text.contains("prepare-run") && !text.contains("skill-loaded"));
        assert!(!text.to_lowercase().contains("multica"));
    }

    /// The hook of a run exits 2 (a block) when the guard program is gone, and runs the guard
    /// when a path has a space.
    #[test]
    fn the_guard_hook_fails_closed_and_survives_spaces() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("with space").join("fogon");
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, "#!/bin/sh\necho \"ran $*\"\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let policy = dir.path().join("a b").join("policy.json");
        let command = guard_hook_command(&program.display().to_string(), &policy.display().to_string());
        let run = |c: &str| std::process::Command::new("sh").args(["-c", c]).output().unwrap();
        let out = run(&command);
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).starts_with("ran guard --policy"));
        std::fs::remove_file(&program).unwrap();
        let out = run(&command);
        assert_eq!(out.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&out.stderr).contains("fogon guard missing"));
    }
}
