//! The file of `fogon apply` and `fogon export` (D139): the agents and projects of one workspace
//! as versionable text.
//!
//! ```yaml
//! schema: 1
//! workspace: "acme"
//! agents:
//!   - name: "dev"
//!     template: "generic"        # where a new agent starts; never changes one that exists
//!     instructions: |
//!       You are a software agent.
//!     profile:
//!       provider: "claude-code"
//!       model: "sonnet"
//!     skills: []
//!     talk:
//!       enabled: false
//!     sandbox:
//!       image: "fogon-sandbox:dev" # optional; the machine's image when left out
//!     mcp_servers:               # optional; `fogon` is always there and never listed
//!       - name: "acme"
//!         transport: stdio
//!         command: "npx"
//!         args: ["-y", "@acme/mcp"]
//!         install: "npm i -g @acme/mcp"  # run once when the sandbox is created
//!         secrets: ["ACME_TOKEN"]        # by name; the values never appear here
//!         tools: ["search"]              # the only tools the agent may call
//!       - name: "docs"
//!         transport: http
//!         url: "https://docs.example.com/mcp"
//!         tools: ["read"]
//! triggers:                    # optional; wake an agent from GitHub (S13). Never a secret: the
//!   - name: "issues"           # orchestrator makes the webhook secret, `fogon trigger rotate-secret` shows one
//!     source: "github"
//!     agent: "dev"             # assigned to the project below
//!     project: "shop"
//!     repos: ["acme/shop"]     # owner/name; none means every repository
//!     events: ["issues.opened", "pull_request"]
//!     title: "{{repo}}: {{title}}"
//!     body: |
//!       {{event}} by {{sender}}: {{url}}
//! projects:
//!   - name: "shop"
//!     key_prefix: "SHOP"
//!     repos:
//!       - url: "https://github.com/acme/shop"
//!         home: true
//!     max_concurrent_runs: 1
//!     default_agent: "dev"
//!     agents: ["dev"]
//!     guardrails: {}             # optional here and on an agent, see `guardrails.rs`
//! ```
//!
//! `schema` is the version of the format (only 1 is known; a file without it is refused) and an
//! unknown key is an error at every level, so a typo is caught instead of ignored. The rendered
//! system prompt of a project is not part of the file: `fogon sync` owns it (D133).

use std::fmt::Write as _;

use fogon_core::factory::application::{
    DECLARED_SCHEMA, Declared, DeclaredAgent, DeclaredProject, FactorySourceError,
};
use fogon_core::work::domain::{
    AgentName, AgentProfile, CanCreate, KeyPrefix, McpServer, McpTransport, Repo, SecretName,
    TalkConfig, Trigger, TriggerName, TriggerSource, WorkspaceName, validate_harness,
    validate_mcp_servers, validate_sandbox_image,
};
use serde::Deserialize;

use crate::guardrails::{GuardrailsYaml, render_guardrails};
use crate::render::quoted;
use crate::{MAX_FILE_BYTES, errors, options};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileDto {
    schema: u32,
    workspace: String,
    #[serde(default)]
    agents: Vec<AgentDto>,
    #[serde(default)]
    projects: Vec<ProjectDto>,
    #[serde(default)]
    triggers: Vec<TriggerYaml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TriggerYaml {
    name: String,
    source: String,
    agent: String,
    project: String,
    #[serde(default)]
    repos: Vec<String>,
    #[serde(default)]
    events: Vec<String>,
    #[serde(default)]
    title: String,
    #[serde(default)]
    body: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentDto {
    name: String,
    template: Option<String>,
    instructions: String,
    profile: ProfileDto,
    #[serde(default)]
    skills: Vec<String>,
    max_parallel_runs: Option<u32>,
    #[serde(default)]
    talk: TalkDto,
    #[serde(default)]
    guardrails: GuardrailsYaml,
    #[serde(default)]
    sandbox: SandboxDto,
    harness: Option<String>,
    can_create: Option<String>,
    #[serde(default)]
    mcp_servers: Vec<McpServerYaml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpServerYaml {
    name: String,
    transport: McpTransportYaml,
    command: Option<String>,
    #[serde(default)]
    args: Vec<String>,
    install: Option<String>,
    url: Option<String>,
    #[serde(default)]
    secrets: Vec<String>,
    #[serde(default)]
    tools: Vec<String>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
enum McpTransportYaml {
    Stdio,
    Http,
}

/// The servers of one agent, checked: the fields of the other transport are refused so a typo is
/// not ignored.
fn mcp_servers(list: Vec<McpServerYaml>) -> Result<Vec<McpServer>, String> {
    let servers = list
        .into_iter()
        .map(|server| {
            let name = server.name;
            let transport = match server.transport {
                McpTransportYaml::Stdio => {
                    if server.url.is_some() {
                        return Err(format!("mcp server {name}: a stdio server has no url"));
                    }
                    McpTransport::Stdio {
                        command: server.command.ok_or_else(|| {
                            format!("mcp server {name}: a stdio server needs a command")
                        })?,
                        args: server.args,
                        install: server.install,
                    }
                }
                McpTransportYaml::Http => {
                    if server.command.is_some()
                        || !server.args.is_empty()
                        || server.install.is_some()
                    {
                        return Err(format!(
                            "mcp server {name}: an http server has no command, args or install"
                        ));
                    }
                    McpTransport::Http {
                        url: server.url.ok_or_else(|| {
                            format!("mcp server {name}: an http server needs a url")
                        })?,
                    }
                }
            };
            Ok(McpServer {
                secrets: server
                    .secrets
                    .iter()
                    .map(|secret| SecretName::new(secret).map_err(|error| error.to_string()))
                    .collect::<Result<_, _>>()?,
                name,
                transport,
                tools: server.tools,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    validate_mcp_servers(&servers).map_err(|error| error.to_string())?;
    Ok(servers)
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct SandboxDto {
    image: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileDto {
    provider: String,
    model: Option<String>,
    effort: Option<String>,
    limits: Option<LimitsDto>,
    runtime: Option<String>,
    label: Option<String>,
    #[serde(default)]
    retry_lost: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsDto {
    minutes: Option<u32>,
    tokens: Option<u64>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TalkDto {
    #[serde(default)]
    enabled: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectDto {
    name: String,
    key_prefix: String,
    #[serde(default)]
    repos: Vec<RepoDto>,
    max_concurrent_runs: Option<u32>,
    default_agent: Option<String>,
    agents: Option<Vec<String>>,
    guardrails: Option<GuardrailsYaml>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoDto {
    url: String,
    #[serde(default)]
    home: bool,
}

fn malformed(location: &str, message: impl Into<String>) -> FactorySourceError {
    FactorySourceError::Malformed {
        location: location.to_owned(),
        line: None,
        column: None,
        message: message.into(),
    }
}

fn agent_name(location: &str, text: &str) -> Result<AgentName, FactorySourceError> {
    AgentName::new(text).map_err(|error| malformed(location, error.to_string()))
}

/// Parses the text of an apply file; `location` only names it in errors.
///
/// # Errors
/// [`FactorySourceError::Malformed`] when the text is not a valid file: unreadable YAML, an
/// unknown key, no `schema` or one that is not 1, a name or key prefix that is not valid.
#[allow(clippy::too_many_lines)] // one pass per kind of thing, as the file reads
pub fn parse_declared(location: &str, text: &str) -> Result<Declared, FactorySourceError> {
    if text.len() > MAX_FILE_BYTES {
        return Err(malformed(location, "the file is too large"));
    }
    let dto: FileDto = serde_saphyr::from_str_with_options(text, options())
        .map_err(|error| errors::map(location, &error))?;
    if dto.schema != DECLARED_SCHEMA {
        return Err(malformed(location, "unsupported schema (only 1 is known)"));
    }
    let workspace = WorkspaceName::new(&dto.workspace)
        .map_err(|error| malformed(location, error.to_string()))?;
    let agents = dto
        .agents
        .into_iter()
        .map(|agent| {
            let mut profile = AgentProfile::new(&agent.profile.provider);
            profile.model = agent.profile.model;
            profile.effort = agent.profile.effort;
            profile.runtime = agent.profile.runtime;
            profile.label = agent.profile.label;
            profile.retry_lost = agent.profile.retry_lost;
            if let Some(limits) = agent.profile.limits {
                profile.limits_minutes = limits.minutes;
                profile.limits_tokens = limits.tokens;
            }
            Ok(DeclaredAgent {
                name: agent_name(location, &agent.name)?,
                template: agent.template,
                instructions: agent.instructions,
                profile,
                skills: agent.skills,
                max_parallel_runs: agent.max_parallel_runs,
                talk: TalkConfig {
                    enabled: agent.talk.enabled,
                },
                guardrails: agent
                    .guardrails
                    .into_domain()
                    .map_err(|error| malformed(location, error.to_string()))?,
                sandbox_image: agent
                    .sandbox
                    .image
                    .map(|image| {
                        validate_sandbox_image(&image)
                            .map(|()| image)
                            .map_err(|error| malformed(location, error.to_string()))
                    })
                    .transpose()?,
                mcp_servers: mcp_servers(agent.mcp_servers).map_err(|e| malformed(location, e))?,
                harness: agent
                    .harness
                    .map(|harness| {
                        validate_harness(&harness)
                            .map(|()| harness)
                            .map_err(|error| malformed(location, error.to_string()))
                    })
                    .transpose()?,
                can_create: agent
                    .can_create
                    .map(|name| {
                        CanCreate::parse(&name)
                            .map_err(|error| malformed(location, error.to_string()))
                    })
                    .transpose()?,
            })
        })
        .collect::<Result<Vec<_>, FactorySourceError>>()?;
    let projects = dto
        .projects
        .into_iter()
        .map(|project| {
            let names = |list: Vec<String>| {
                list.iter()
                    .map(|name| agent_name(location, name))
                    .collect::<Result<Vec<_>, _>>()
            };
            Ok(DeclaredProject {
                name: project.name,
                key_prefix: KeyPrefix::new(&project.key_prefix)
                    .map_err(|error| malformed(location, error.to_string()))?,
                repos: project
                    .repos
                    .into_iter()
                    .map(|repo| Repo {
                        url: repo.url,
                        home: repo.home,
                    })
                    .collect(),
                max_concurrent_runs: project.max_concurrent_runs,
                default_agent: project
                    .default_agent
                    .map(|name| agent_name(location, &name))
                    .transpose()?,
                agents: project.agents.map(names).transpose()?,
                guardrails: project
                    .guardrails
                    .map(GuardrailsYaml::into_domain)
                    .transpose()
                    .map_err(|error| malformed(location, error.to_string()))?,
            })
        })
        .collect::<Result<Vec<_>, FactorySourceError>>()?;
    let triggers = dto
        .triggers
        .into_iter()
        .map(|trigger| {
            let bad = |error: fogon_core::work::domain::DomainError| {
                malformed(location, format!("trigger {}: {error}", trigger.name))
            };
            Trigger::new(
                workspace.clone(),
                TriggerName::new(&trigger.name).map_err(bad)?,
                TriggerSource::parse(&trigger.source).map_err(bad)?,
                agent_name(location, &trigger.agent)?,
                &trigger.project,
                &trigger.repos,
                &trigger.events,
                &trigger.title,
                &trigger.body,
                0,
            )
            .map_err(bad)
        })
        .collect::<Result<Vec<_>, FactorySourceError>>()?;
    Ok(Declared {
        workspace,
        agents,
        projects,
        triggers,
    })
}

/// `key: text` as a YAML block scalar when that reads back exactly, else a quoted one.
fn put_text(out: &mut String, indent: usize, key: &str, text: &str) {
    let pad = " ".repeat(indent);
    match block_lines(text) {
        Some((indicator, lines)) => {
            let _ = writeln!(out, "{pad}{key}: {indicator}");
            for line in lines {
                if line.is_empty() {
                    out.push('\n');
                } else {
                    let _ = writeln!(out, "{pad}  {line}");
                }
            }
        }
        None => {
            let _ = writeln!(out, "{pad}{key}: {}", quoted(text));
        }
    }
}

/// The header (`|`, `|-` or `|+`) and the lines of a block scalar for `text`, when it has an exact
/// one: several lines, a first line that starts with a non-blank character, no control or
/// invisible formatting character, no line of blanks only (which a block may not keep).
fn block_lines(text: &str) -> Option<(&'static str, Vec<&str>)> {
    if !text.contains('\n') {
        return None;
    }
    let body = text.trim_end_matches('\n');
    let trailing = text.len() - body.len();
    let first = body.chars().next()?;
    if first.is_whitespace() {
        return None;
    }
    let plain = body.chars().all(|c| {
        c == '\n'
            || (!c.is_control()
                && (c == ' ' || !c.is_whitespace())
                && !fogon_core::shared::domain::is_cf(c))
    });
    if !plain
        || body
            .lines()
            .any(|line| !line.is_empty() && line.trim().is_empty())
    {
        return None;
    }
    let mut lines: Vec<&str> = body.split('\n').collect();
    let indicator = match trailing {
        0 => "|-",
        1 => "|",
        extra => {
            lines.extend(std::iter::repeat_n("", extra - 1));
            "|+"
        }
    };
    Some((indicator, lines))
}

fn put_opt(out: &mut String, indent: usize, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        let _ = writeln!(out, "{}{key}: {}", " ".repeat(indent), quoted(value));
    }
}

pub(crate) fn put_list(out: &mut String, indent: usize, key: &str, items: &[String]) {
    let pad = " ".repeat(indent);
    if items.is_empty() {
        let _ = writeln!(out, "{pad}{key}: []");
    } else {
        let _ = writeln!(out, "{pad}{key}:");
        for item in items {
            let _ = writeln!(out, "{pad}  - {}", quoted(item));
        }
    }
}

fn render_mcp_servers(out: &mut String, servers: &[McpServer]) {
    if servers.is_empty() {
        return;
    }
    out.push_str("    mcp_servers:\n");
    for server in servers {
        let _ = writeln!(out, "      - name: {}", quoted(&server.name));
        match &server.transport {
            McpTransport::Stdio {
                command,
                args,
                install,
            } => {
                out.push_str("        transport: stdio\n");
                let _ = writeln!(out, "        command: {}", quoted(command));
                if !args.is_empty() {
                    put_list(out, 8, "args", args);
                }
                put_opt(out, 8, "install", install.as_deref());
            }
            McpTransport::Http { url } => {
                out.push_str("        transport: http\n");
                let _ = writeln!(out, "        url: {}", quoted(url));
            }
        }
        if !server.secrets.is_empty() {
            let names: Vec<String> = server.secrets.iter().map(ToString::to_string).collect();
            put_list(out, 8, "secrets", &names);
        }
        put_list(out, 8, "tools", &server.tools);
    }
}

/// The text of an apply file for `declared`, in canonical order; reading it back gives the same
/// value and rendering that again gives the same text.
#[must_use]
#[allow(clippy::too_many_lines)] // one pass per kind of thing, as the file reads
pub fn render_declared(declared: &Declared) -> String {
    let declared = declared.clone().canonical();
    let mut out = String::from(
        "# Agents and projects of a workspace, for `fogon apply -f` (D139). Written by `fogon export`; edit freely.\n",
    );
    let _ = writeln!(out, "schema: {DECLARED_SCHEMA}");
    let _ = writeln!(out, "workspace: {}", quoted(declared.workspace.as_str()));
    if declared.agents.is_empty() {
        out.push_str("agents: []\n");
    } else {
        out.push_str("agents:\n");
    }
    for agent in &declared.agents {
        let _ = writeln!(out, "  - name: {}", quoted(agent.name.as_str()));
        put_opt(&mut out, 4, "template", agent.template.as_deref());
        put_text(&mut out, 4, "instructions", &agent.instructions);
        let profile = &agent.profile;
        out.push_str("    profile:\n");
        let _ = writeln!(out, "      provider: {}", quoted(&profile.provider));
        put_opt(&mut out, 6, "model", profile.model.as_deref());
        put_opt(&mut out, 6, "effort", profile.effort.as_deref());
        if profile.limits_minutes.is_some() || profile.limits_tokens.is_some() {
            out.push_str("      limits:\n");
            if let Some(minutes) = profile.limits_minutes {
                let _ = writeln!(out, "        minutes: {minutes}");
            }
            if let Some(tokens) = profile.limits_tokens {
                let _ = writeln!(out, "        tokens: {tokens}");
            }
        }
        put_opt(&mut out, 6, "runtime", profile.runtime.as_deref());
        put_opt(&mut out, 6, "label", profile.label.as_deref());
        if profile.retry_lost {
            out.push_str("      retry_lost: true\n");
        }
        put_list(&mut out, 4, "skills", &agent.skills);
        if let Some(max) = agent.max_parallel_runs {
            let _ = writeln!(out, "    max_parallel_runs: {max}");
        }
        out.push_str("    talk:\n");
        let _ = writeln!(out, "      enabled: {}", agent.talk.enabled);
        if let Some(image) = &agent.sandbox_image {
            out.push_str("    sandbox:\n");
            let _ = writeln!(out, "      image: {}", quoted(image));
        }
        render_mcp_servers(&mut out, &agent.mcp_servers);
        if let Some(harness) = &agent.harness {
            let _ = writeln!(out, "    harness: {}", quoted(harness));
        }
        if let Some(can_create) = agent.can_create {
            let _ = writeln!(out, "    can_create: {}", quoted(can_create.as_str()));
        }
        render_guardrails(&mut out, 4, &agent.guardrails, false);
    }
    if declared.projects.is_empty() {
        out.push_str("projects: []\n");
    } else {
        out.push_str("projects:\n");
    }
    for project in &declared.projects {
        let _ = writeln!(out, "  - name: {}", quoted(&project.name));
        let _ = writeln!(
            out,
            "    key_prefix: {}",
            quoted(project.key_prefix.as_str())
        );
        if project.repos.is_empty() {
            out.push_str("    repos: []\n");
        } else {
            out.push_str("    repos:\n");
        }
        for repo in &project.repos {
            let _ = writeln!(out, "      - url: {}", quoted(&repo.url));
            if repo.home {
                out.push_str("        home: true\n");
            }
        }
        if let Some(max) = project.max_concurrent_runs {
            let _ = writeln!(out, "    max_concurrent_runs: {max}");
        }
        put_opt(
            &mut out,
            4,
            "default_agent",
            project.default_agent.as_ref().map(AgentName::as_str),
        );
        if let Some(agents) = &project.agents {
            let names: Vec<String> = agents.iter().map(ToString::to_string).collect();
            put_list(&mut out, 4, "agents", &names);
        }
        if let Some(guardrails) = &project.guardrails {
            render_guardrails(&mut out, 4, guardrails, true);
        }
    }
    if !declared.triggers.is_empty() {
        out.push_str("triggers:\n");
    }
    for trigger in &declared.triggers {
        let _ = writeln!(out, "  - name: {}", quoted(trigger.name.as_str()));
        let _ = writeln!(out, "    source: {}", quoted(trigger.source.as_str()));
        let _ = writeln!(out, "    agent: {}", quoted(trigger.agent.as_str()));
        let _ = writeln!(out, "    project: {}", quoted(&trigger.project));
        put_list(&mut out, 4, "repos", &trigger.repos);
        put_list(&mut out, 4, "events", &trigger.events);
        put_text(&mut out, 4, "title", &trigger.title);
        put_text(&mut out, 4, "body", &trigger.body);
    }
    out
}
