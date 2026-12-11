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
/// The shared compilation cache; its server runs in its own sandbox (`fogon-runtime.sh`).
const SCCACHE_SOCKET: &str = "~/.fogon/run/sccache.sock";
/// The agent user's Docker engine (colima, sharing only the workspaces).
const DOCKER_SOCKET: &str = "~/.colima/default/docker.sock";
/// Where QA's emulators listen (FOGO-140, ADR 0016, D74): the only place QA's sandbox may bind or
/// connect Unix sockets besides the two above, and write there. No TCP, loopback or LAN opening.
const QA_SOCKETS: &str = "~/.fogon/run/qa-sockets";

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
    let mut allow_write = vec!["~/.cargo/registry", "~/.cargo/git", "~/.npm"];
    // The project agent runs the QA tests of its project, so it gets the same sockets.
    allow_unix_sockets.push(QA_SOCKETS);
    allow_write.push(QA_SOCKETS);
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
    #[serde(rename = "UserPromptSubmit", skip_serializing_if = "Vec::is_empty")]
    user_prompt_submit: Vec<Matcher>,
    #[serde(rename = "Stop", skip_serializing_if = "Vec::is_empty")]
    stop: Vec<Matcher>,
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

/// A clone of a project repository takes seconds; a slow network gets a few minutes.
const CLONE_TIMEOUT_SECONDS: u32 = 300;

/// A memory hook reads the run's issue, its wakeups and the local database: seconds at most.
const PACK_TIMEOUT_SECONDS: u32 = 60;

/// The command Claude Code runs before every turn of the agent (D70), outside its sandbox: it
/// clones each project repository the run directory lacks. `repos` are plain `https://` URLs.
pub(super) fn prepare_run_command(guard: &str, repos: &[String]) -> String {
    repos
        .iter()
        .fold(format!("{guard} prepare-run"), |command, url| {
            command + " --repo '" + url + "'"
        })
}

/// The hooks of every turn: the clone of the project repositories (D70), then the context pack
/// (D64). None when there is neither.
fn turn_hooks(guard: &str, repos: &[String], pack: Option<String>) -> Vec<Matcher> {
    let mut hooks = Vec::new();
    if !repos.is_empty() {
        hooks.push(Hook {
            kind: "command",
            command: prepare_run_command(guard, repos),
            timeout: Some(CLONE_TIMEOUT_SECONDS),
        });
    }
    if let Some(command) = pack {
        hooks.push(Hook {
            kind: "command",
            command,
            timeout: Some(PACK_TIMEOUT_SECONDS),
        });
    }
    if hooks.is_empty() {
        return Vec::new();
    }
    vec![Matcher {
        matcher: None,
        hooks,
    }]
}

/// The turn meter hook (E-002): after every tool call Claude Code runs `fogon turn-meter`, which
/// adds one line of context. A few files and no network: seconds at most, and it never fails.
const TURN_METER_TIMEOUT_SECONDS: u32 = 30;
/// The skill hook opens the state database and writes one row.
const SKILL_LOADED_TIMEOUT_SECONDS: u32 = 10;

/// The `PostToolUse` hooks of an agent: the turn meter when its toggle is on, else none. The
/// limits of the agent's profile travel in the command, so the hook needs no file to read them.
fn post_tool_use_hooks(
    policy: &AgentPolicy,
    guard: &str,
    memory: Option<&MemoryHooks>,
) -> Vec<Matcher> {
    let mut matchers = Vec::new();
    // D99: after a `Skill` call or a read of a `SKILL.md`, the skill is noted for the run.
    if let Some(command) = memory.and_then(|m| m.skill_loaded.clone()) {
        matchers.push(Matcher {
            matcher: Some("Skill|Read"),
            hooks: vec![Hook {
                kind: "command",
                command,
                timeout: Some(SKILL_LOADED_TIMEOUT_SECONDS),
            }],
        });
    }
    if !policy.turn_meter {
        return matchers;
    }
    let mut command = format!("{guard} turn-meter");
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

/// The command Claude Code runs before every tool call of the agent of `station`.
pub(super) fn hook_command(guard: &str, dir: &str, station: &str) -> String {
    format!("{guard} guard --policy {dir}/stations/{station}/policy.json")
}

/// Claude Code deny rules for an agent's `deny_write` globs (FOGO-176, `.fogon/specs/FOGO-176.md`).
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
    memory: Option<&MemoryHooks>,
) -> String {
    let repos = options.repos_of(&policy.station);
    let mut deny: Vec<String> = ALWAYS_DENIED
        .iter()
        .map(|rule| (*rule).to_owned())
        .collect();
    deny.push(format!("Read(/{dir}/claude-oauth-token)"));
    deny.push(format!("Read(/{dir}/github-token)"));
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
            post_tool_use: post_tool_use_hooks(policy, guard, memory),
            user_prompt_submit: turn_hooks(guard, repos, memory.map(|m| m.pack.clone())),
            stop: memory.map_or_else(Vec::new, |m| {
                vec![Matcher {
                    matcher: None,
                    hooks: vec![Hook {
                        kind: "command",
                        command: m.reflected.clone(),
                        timeout: Some(PACK_TIMEOUT_SECONDS),
                    }],
                }]
            }),
        },
        sandbox: sandbox(policy, options, os_sandbox),
        env: GIT_ENV.into_iter().collect(),
        attribution: options.attribution.then_some(FOGON_ATTRIBUTION),
    })
}

/// Tokens of an agent's context pack (D64).
const PACK_BUDGET: u32 = 8_000;

/// The flags of `fogon-mcp` for the agent of `station`: the project (the memory's space), the
/// agent, memory path and budget the agent cannot choose (ADR 0010), and `--network` when its
/// policy lets it read outside text (D67): that decides the taint, per project agent.
fn memory_args(station: &str, project: &str, mcp: &McpSettings, network: bool) -> Vec<String> {
    let mut args = vec![
        "--project".to_owned(),
        project.to_owned(),
        "--agent".to_owned(),
        station.to_owned(),
        "--db".to_owned(),
        mcp.memory.display().to_string(),
        "--budget".to_owned(),
        PACK_BUDGET.to_string(),
    ];
    if network {
        args.push("--network".to_owned());
    }
    args
}

/// `mcp.json` of an agent: starts `fogon-mcp serve` with [`memory_args`]. Passed to the provider
/// CLI with `--mcp-config`.
pub(super) fn mcp_json(station: &str, project: &str, mcp: &McpSettings, network: bool) -> String {
    let mut args = vec!["serve".to_owned()];
    args.extend(memory_args(station, project, mcp, network));
    // Only the server writes problem reports (D103); the pack and reflection hooks do not take it.
    if !mcp.state.as_os_str().is_empty() {
        args.extend(["--state-db".to_owned(), mcp.state.display().to_string()]);
    }
    pretty(&serde_json::json!({
        "mcpServers": { "fogon-memory": {
            "command": mcp.server.display().to_string(),
            "args": args,
        } }
    }))
}

/// The memory hooks of an agent with a project, run outside its sandbox: before every turn the
/// context pack and the reflection wakeup (D64, D71), and when a turn would end the reflection
/// check (D71). The paths were refused if they need quoting.
pub(super) struct MemoryHooks {
    pack: String,
    reflected: String,
    /// The `PostToolUse` hook that notes the skills the agent loads (D99); only when the install
    /// gives a state database.
    skill_loaded: Option<String>,
}

impl MemoryHooks {
    pub(super) fn new(station: &str, project: &str, mcp: &McpSettings, network: bool) -> Self {
        let args = memory_args(station, project, mcp, network).join(" ");
        let server = mcp.server.display();
        Self {
            pack: format!("{server} pack {args}"),
            reflected: format!("{server} reflected {args}"),
            skill_loaded: (!mcp.state.as_os_str().is_empty()).then(|| {
                format!(
                    "{server} skill-loaded --project {project} --state-db {}",
                    mcp.state.display()
                )
            }),
        }
    }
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
            None,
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
            post_tool_use_hooks(policy, "/opt/fogon/bin/fogon", None)[0].hooks[0]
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

    #[test]
    fn the_memory_server_gets_network_only_when_the_policy_has_it() {
        let mcp = McpSettings {
            server: "/bin/fogon-mcp".into(),
            memory: "/h/memory.db".into(),
            state: "/h/state.db".into(),
            projects: std::collections::BTreeMap::from([("shop".to_owned(), "shop".to_owned())]),
        };
        let with = mcp_json("shop", "shop", &mcp, true);
        let without = mcp_json("shop", "shop", &mcp, false);
        assert!(with.contains("--network"), "{with}");
        assert!(!without.contains("--network"), "{without}");
        assert!(without.contains("--agent") && without.contains("shop"));
        assert!(!with.contains("--role") && !with.contains("--outside-role"));
    }

    /// D99: with a state database the agent's settings note the skills it loads, after a `Skill`
    /// call or a read; without one there is no such hook, and the turn meter stays as it was.
    #[test]
    fn the_skills_an_agent_loads_are_noted_after_a_skill_call_or_a_read() {
        let mut mcp = McpSettings {
            server: "/bin/fogon-mcp".into(),
            memory: "/h/memory.db".into(),
            state: "/h/state.db".into(),
            projects: std::collections::BTreeMap::from([("shop".to_owned(), "shop".to_owned())]),
        };
        let hooks = MemoryHooks::new("shop", "shop", &mcp, false);
        let mut policy = policy(None, None);
        policy.turn_meter = true;
        let matchers = post_tool_use_hooks(&policy, "/opt/fogon/bin/fogon", Some(&hooks));
        assert_eq!(matchers.len(), 2, "the skill hook and the turn meter");
        assert_eq!(matchers[0].matcher, Some("Skill|Read"));
        assert_eq!(
            matchers[0].hooks[0].command,
            "/bin/fogon-mcp skill-loaded --project shop --state-db /h/state.db"
        );
        assert_eq!(matchers[1].matcher, Some("*"));
        policy.turn_meter = false;
        let only = post_tool_use_hooks(&policy, "/opt/fogon/bin/fogon", Some(&hooks));
        assert_eq!(only.len(), 1);
        // No state database: no hook.
        mcp.state = std::path::PathBuf::new();
        let hooks = MemoryHooks::new("shop", "shop", &mcp, false);
        assert!(post_tool_use_hooks(&policy, "/opt/fogon/bin/fogon", Some(&hooks)).is_empty());
    }
}
