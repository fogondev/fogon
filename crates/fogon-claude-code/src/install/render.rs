//! The files an install writes: `policy.json`, `settings.json` and the manifest `permissions.json`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::{Deserialize, Serialize};

use fogon_core::factory::application::{CiGateSettings, InstallOptions, McpSettings, RolePolicy};
use fogon_core::factory::domain::GitScope;
use fogon_core::workflow::domain::transitions::WorkflowPolicy;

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
    /// D83: written only when on, so the policies of other installs do not change.
    #[serde(skip_serializing_if = "is_off")]
    open_commands: bool,
    /// FOGO-178: written only when the install has the project tables, so other policies stay as are.
    #[serde(skip_serializing_if = "Option::is_none")]
    workflow: Option<&'a WorkflowPolicy>,
}

/// `policy.json`: what the guard enforces for the role.
pub(super) fn policy_json(
    policy: &RolePolicy,
    open_commands: bool,
    workflow: Option<&WorkflowPolicy>,
) -> String {
    pretty(&PolicyFile {
        role: &policy.role,
        write: &policy.write,
        deny_write: &policy.deny_write,
        commands: &policy.commands,
        multica: &policy.multica,
        network: policy.network,
        git_scope: policy.git_scope.map(GitScope::as_str),
        gh: policy.gh.as_deref(),
        open_commands,
        workflow,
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

/// D68 (CISO G1 and H1-H3 on FOGO-116): Claude Code's OS sandbox around every Bash command and
/// the processes it starts, `multica` included. The guard sees tool calls; the sandbox confines
/// the code a role runs (`make test`, a pull request's build), which shares the OS user that owns
/// Brasa's database and Multica's task file. MCP servers and hooks run outside it.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Sandbox {
    enabled: bool,
    /// Never start a role without it.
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

/// Hosts every role's tools need: GitHub, crates.io and npm.
const ALLOWED_DOMAINS: [&str; 9] = [
    "github.com",
    "api.github.com",
    "codeload.github.com",
    "objects.githubusercontent.com",
    // Where `gh run view --log` reads CI logs from; without it no role can see why CI failed.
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
/// The role that runs pull-request code and starts the emulators.
pub(super) const QA_ROLE: &str = "qa";
/// The mechanical integration gate (D76).
pub(super) const CI_GATE_ROLE: &str = "ci-gate";
/// Where QA's emulators listen (FOGO-140, ADR 0016, D74): the only place QA's sandbox may bind or
/// connect Unix sockets besides the two above, and write there. No TCP, loopback or LAN opening.
const QA_SOCKETS: &str = "~/.fogon/run/qa-sockets";

/// Whether this policy starts the emulators: the QA role, or a project agent.
pub(super) fn runs_qa(policy: &RolePolicy, options: &InstallOptions) -> bool {
    policy.role == QA_ROLE
        || options
            .project_agents
            .iter()
            .any(|agent| agent.station == policy.role)
}

/// `os_sandbox` is false only for the eval container (D75): Claude Code's OS sandbox needs user
/// namespaces, which that container forbids on purpose, and the container itself is the boundary.
/// Only `enabled` and `failIfUnavailable` change; every other field stays as D68 renders it.
fn sandbox(policy: &RolePolicy, options: &InstallOptions, os_sandbox: bool) -> Sandbox {
    let orchestrator_host = options.orchestrator_host.as_deref();
    let mut allowed_domains: Vec<String> = ALLOWED_DOMAINS.map(str::to_owned).into();
    allowed_domains.extend(orchestrator_host.map(str::to_owned));
    let mut allow_unix_sockets = vec![SCCACHE_SOCKET];
    // CISO H2: the engine reaches any network and every checkout, so only roles that run docker.
    if policy.commands.iter().any(|command| command == "docker") {
        allow_unix_sockets.push(DOCKER_SOCKET);
    }
    let mut allow_write = vec!["~/.cargo/registry", "~/.cargo/git", "~/.npm"];
    // The project agent also runs the QA tests of its project, so it gets the same sockets.
    if runs_qa(policy, options) {
        allow_unix_sockets.push(QA_SOCKETS);
        allow_write.push(QA_SOCKETS);
    }
    Sandbox {
        enabled: os_sandbox,
        fail_if_unavailable: os_sandbox,
        allow_unsandboxed_commands: false,
        filesystem: SandboxFilesystem {
            allow_write,
            // CISO B2 (FOGO-138) and N3 (FOGO-139): fogond's bearer token, and the directory
            // where it is staged, stay out of every role's reach.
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
    /// E-002: the turn meter, only for a role whose document turns the toggle on.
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

/// The command Claude Code runs before every turn of the role (D70), outside its sandbox: it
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

/// The `PostToolUse` hooks of a role: the turn meter when its toggle is on, else none.
fn post_tool_use_hooks(policy: &RolePolicy, guard: &str) -> Vec<Matcher> {
    if !policy.turn_meter {
        return Vec::new();
    }
    vec![Matcher {
        matcher: Some("*"),
        hooks: vec![Hook {
            kind: "command",
            command: format!("{guard} turn-meter"),
            timeout: Some(TURN_METER_TIMEOUT_SECONDS),
        }],
    }]
}

/// The command Claude Code runs before every tool call of the role.
pub(super) fn hook_command(guard: &str, dir: &str, role: &str) -> String {
    format!("{guard} guard --policy {dir}/roles/{role}/policy.json")
}

/// Claude Code deny rules for a role's `deny_write` globs (FOGO-176, `.fogon/specs/FOGO-176.md`).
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

/// `settings.json` of the role's `CLAUDE_CONFIG_DIR`: deny rules, the guard, the turn hooks
/// (clone, and the context pack when the role has an agent) and the sandbox. Of `options` it
/// reads the attribution, the orchestrator host and the repositories. `os_sandbox` is false only
/// for the eval container (see [`sandbox`]).
pub(super) fn settings_json(
    policy: &RolePolicy,
    guard: &str,
    (dir, os_sandbox): (&str, bool),
    options: &InstallOptions,
    memory: Option<&MemoryHooks>,
) -> String {
    if policy.role == CI_GATE_ROLE {
        return ci_gate_settings_json(policy, guard, (dir, os_sandbox), options);
    }
    let repos = options.repos_of(&policy.role);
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
                    command: hook_command(guard, dir, &policy.role),
                    timeout: None,
                }],
            }],
            post_tool_use: post_tool_use_hooks(policy, guard),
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

/// The mechanical gate (D76): no tool at all for its model, even when the hook is missing (CISO
/// N3). Every built-in tool, `Skill`, `Agent` and every MCP tool are denied; no MCP server is
/// declared; the only hooks are the guard (which refuses every command of the role) and, when the
/// install has the inputs, the one `UserPromptSubmit` hook that decides.
const CI_GATE_DENY: [&str; 15] = [
    "Bash",
    "Read",
    "Edit",
    "Write",
    "MultiEdit",
    "NotebookEdit",
    "Glob",
    "Grep",
    "WebFetch",
    "WebSearch",
    "Task",
    "TodoWrite",
    "Skill",
    "Agent",
    "mcp__*",
];

/// The bounded wait of the gate (1800 s) plus 300 s for the writes before and after it.
const CI_GATE_TIMEOUT_SECONDS: u32 = 2100;

/// The command of the `ci-gate` hook (`fogon gate integration`).
pub(super) fn ci_gate_command(guard: &str, gate: &CiGateSettings) -> String {
    let mut command = format!(
        "{guard} gate integration --gh {} --chief-of-staff {}",
        gate.gh.display(),
        gate.chief_of_staff
    );
    for project in &gate.projects {
        let _ = write!(
            command,
            " --project {}={}@{}",
            project.id, project.url, project.base
        );
    }
    command
}

fn ci_gate_settings_json(
    policy: &RolePolicy,
    guard: &str,
    (dir, os_sandbox): (&str, bool),
    options: &InstallOptions,
) -> String {
    let user_prompt_submit = options.ci_gate.as_ref().map_or_else(Vec::new, |gate| {
        vec![Matcher {
            matcher: None,
            hooks: vec![Hook {
                kind: "command",
                command: ci_gate_command(guard, gate),
                timeout: Some(CI_GATE_TIMEOUT_SECONDS),
            }],
        }]
    });
    pretty(&Settings {
        permissions: Permissions {
            deny: CI_GATE_DENY.map(str::to_owned).into(),
        },
        hooks: Hooks {
            pre_tool_use: vec![Matcher {
                matcher: Some("*"),
                hooks: vec![Hook {
                    kind: "command",
                    command: hook_command(guard, dir, &policy.role),
                    timeout: None,
                }],
            }],
            post_tool_use: Vec::new(),
            user_prompt_submit,
            stop: Vec::new(),
        },
        sandbox: sandbox(policy, options, os_sandbox),
        env: GIT_ENV.into_iter().collect(),
        attribution: None,
    })
}

/// Tokens of a role's context pack (D64; ADR-001: from 4 k for the Chief of Staff and DevOps
/// to 12 k for the Architect, who reads the most).
pub(super) fn pack_budget(role: &str) -> u32 {
    match role {
        "chief-of-staff" | "devops" => 4_000,
        "architect" => 12_000,
        "developer" | "ciso" => 8_000,
        _ => 6_000,
    }
}

/// The flags of `fogon-mcp` for a role: the project (the memory's space), the role, agent, memory
/// path and budget the agent cannot choose (ADR 0010), and the roles whose agents read outside
/// text (D67). The role is not a memory key: it only drives the D67 taint check.
fn memory_args(role: &str, agent: &str, mcp: &McpSettings, outside: &[&str]) -> Vec<String> {
    let mut args = vec![
        "--project".to_owned(),
        mcp.project_of(role).to_owned(),
        "--role".to_owned(),
        role.to_owned(),
        "--agent".to_owned(),
        agent.to_owned(),
        "--db".to_owned(),
        mcp.memory.display().to_string(),
        "--budget".to_owned(),
        pack_budget(role).to_string(),
    ];
    // D67 and CISO E1: the roles whose agents read outside text, from the installed policies.
    for role in outside {
        args.push("--outside-role".to_owned());
        args.push((*role).to_owned());
    }
    args
}

/// `mcp.json` of a role: starts `fogon-mcp serve` with [`memory_args`]. Passed to the provider
/// CLI with `--mcp-config`.
pub(super) fn mcp_json(role: &str, agent: &str, mcp: &McpSettings, outside: &[&str]) -> String {
    let mut args = vec!["serve".to_owned()];
    args.extend(memory_args(role, agent, mcp, outside));
    pretty(&serde_json::json!({
        "mcpServers": { "fogon-memory": {
            "command": mcp.server.display().to_string(),
            "args": args,
        } }
    }))
}

/// The memory hooks of a role with an agent, run outside its sandbox: before every turn the
/// context pack and the reflection wakeup (D64, D71), and when a turn would end the reflection
/// check (D71). The paths were refused if they need quoting.
pub(super) struct MemoryHooks {
    pack: String,
    reflected: String,
}

impl MemoryHooks {
    pub(super) fn new(role: &str, agent: &str, mcp: &McpSettings, outside: &[&str]) -> Self {
        let args = memory_args(role, agent, mcp, outside).join(" ");
        let server = mcp.server.display();
        Self {
            pack: format!("{server} pack {args}"),
            reflected: format!("{server} reflected {args}"),
        }
    }
}

/// The memory settings of an install, as recorded in the manifest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct McpRecord {
    pub(super) server: String,
    pub(super) memory: String,
    /// Absent in the manifests written before memory was per project: the check then reports
    /// drift and a new install records it.
    #[serde(default)]
    pub(super) project: String,
    pub(super) agents: BTreeMap<String, String>,
    /// The project of each station that has its own (D105); absent in the older manifests.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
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
    pub(super) roles: Vec<String>,
    /// Absent in manifests written before the memory server: those installs had no `mcp.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) mcp: Option<McpRecord>,
    /// Absent in manifests written before the sandbox let `multica` reach its server (D68).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) orchestrator_host: Option<String>,
    /// Absent in manifests written before the clone hook (D70): those installs had none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) repos: Vec<String>,
    /// Absent in manifests written before the CI gate (D76): those installs had no hook for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) ci_gate: Option<CiGateRecord>,
    /// Written only when off (D82, a microVM per role); absent means on, as every install before.
    #[serde(default = "os_sandbox_on", skip_serializing_if = "is_on")]
    pub(super) os_sandbox: bool,
    /// Written only when on (D83, a microVM per role); absent means the allow-lists apply.
    #[serde(default, skip_serializing_if = "is_off")]
    pub(super) open_commands: bool,
    /// Written only when the install rendered the project tables (FOGO-178).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) workflow: Option<WorkflowPolicy>,
    /// Written only when some agent was allowed something from an approval card (D59), by role.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(super) allow: BTreeMap<String, Vec<AllowRecord>>,
    /// Written only when the install is of project agents (D105), not of the old roles.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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

/// The CI gate's inputs of an install, as recorded in the manifest.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct CiGateRecord {
    pub(super) gh: String,
    pub(super) chief_of_staff: String,
    /// `<id>=<url>@<base>` per project.
    pub(super) projects: Vec<(String, String, String)>,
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
            turn_meter: false,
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

    /// FOGO-74, AC 34: both keys are written when the role has them and only then.
    #[test]
    fn policy_json_writes_git_scope_and_gh_only_for_a_role_that_has_them() {
        let with = policy(Some(GitScope::Workdir), Some(vec!["pr view".to_owned()]));
        let text = policy_json(&with, false, None);
        assert!(text.contains("\"git_scope\": \"workdir\""), "{text}");
        assert!(text.contains("\"pr view\""), "{text}");
        let without = policy_json(&policy(None, None), false, None);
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
            repos: Vec::new(),
            ci_gate: None,
            workflow: None,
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

    /// D83: `open_commands` is written only when on.
    #[test]
    fn policy_json_writes_open_commands_only_when_on() {
        let text = policy_json(&policy(None, None), true, None);
        assert!(text.contains("\"open_commands\": true"), "{text}");
    }
}
