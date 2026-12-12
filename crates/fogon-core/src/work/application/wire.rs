//! The JSON shapes of the orchestrator protocol (`.fogon/contracts/orchestrator.yaml`), shared by
//! the HTTP server and the HTTP client so the two cannot drift apart. They are plain data with
//! `serde`; the domain types stay free of any wire format, and every conversion back to the domain
//! goes through its own constructors and parsers, so a bad value is a [`DomainError`].
//!
//! Names are `snake_case`, ids and keys are strings, times are Unix milliseconds. An absent
//! optional field and `null` mean the same.

use serde::{Deserialize, Serialize};

use super::{
    AuditEntry, AuditOutcome, Completion, EventsAck, HeartbeatReply, PromptPack, ProposalView,
    RunTask, TicketOutcome, WorkspaceTicketView,
};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, Author, CanCreate, ClaimRequest, CommandPattern, CommandRules,
    Conversation, ConversationId, ConversationMessage, ConversationStatus, Creation,
    DEFAULT_TALK_BUDGET_TOKENS, DomainError, EventKind, Failure, GuardLimits, GuardScript,
    Guardrails, HostPattern, KeyPrefix, Lease, McpServer, McpTransport, Message, MessageId,
    NetworkRules, Origin, Outcome, PathPattern, PrRules, Project, ProposedTicket, Repo,
    Requirements, Run, RunEvent, RunId, RunStatus, RunUsage, SecretName, TalkConfig, TalkSettings,
    Ticket, TicketId, TicketResult, TicketSession, TicketStatus, Trigger, TriggerName,
    TriggerSource, WorkspaceName, WorkspaceTicket, validate_mcp_servers,
};

fn unknown(kind: &'static str, name: &str) -> DomainError {
    DomainError::Unknown {
        kind,
        name: crate::shared::domain::quote(name),
    }
}

/// An agent profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProfileDto {
    /// The provider (`claude-code`).
    pub provider: String,
    /// The runtime it must run on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    /// The label a runtime must have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Whether a lost run is retried.
    #[serde(default)]
    pub retry_lost: bool,
    /// The minutes the profile allows a run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits_minutes: Option<u32>,
    /// The tokens the profile allows a run (D133).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits_tokens: Option<u64>,
    /// The model of the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The reasoning effort of the agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The system prompt rendered when the configuration was applied.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub system_prompt: Option<String>,
}

impl From<&AgentProfile> for ProfileDto {
    fn from(p: &AgentProfile) -> Self {
        Self {
            provider: p.provider.clone(),
            runtime: p.runtime.clone(),
            label: p.label.clone(),
            retry_lost: p.retry_lost,
            limits_minutes: p.limits_minutes,
            limits_tokens: p.limits_tokens,
            model: p.model.clone(),
            effort: p.effort.clone(),
            system_prompt: p.system_prompt.clone(),
        }
    }
}

impl From<ProfileDto> for AgentProfile {
    fn from(dto: ProfileDto) -> Self {
        let mut profile = AgentProfile::new(&dto.provider);
        profile.runtime = dto.runtime;
        profile.label = dto.label;
        profile.retry_lost = dto.retry_lost;
        profile.limits_minutes = dto.limits_minutes;
        profile.limits_tokens = dto.limits_tokens;
        profile.model = dto.model;
        profile.effort = dto.effort;
        profile.system_prompt = dto.system_prompt;
        profile
    }
}

/// The command rules of the guardrails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandRulesDto {
    /// Patterns a command must match when the list is not empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
    /// Patterns of commands that never run.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub deny: Vec<String>,
}

/// The network rules of the guardrails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkRulesDto {
    /// Host names or `*.domain` wildcards.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allow: Vec<String>,
}

/// The ceilings of the guardrails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardLimitsDto {
    /// Minutes of wall clock.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minutes: Option<u32>,
    /// Tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<u64>,
}

/// The pull request rules of the guardrails.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrRulesDto {
    /// The most lines a pull request may change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_lines: Option<u32>,
    /// Paths a pull request may not touch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub protected_paths: Vec<String>,
}

/// The guardrails of an agent or a project (S8); absent and empty mean the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardrailsDto {
    /// Which commands run.
    #[serde(default)]
    pub commands: CommandRulesDto,
    /// Which hosts are reachable.
    #[serde(default)]
    pub network: NetworkRulesDto,
    /// The ceilings on a run.
    #[serde(default)]
    pub limits: GuardLimitsDto,
    /// The pull request rules.
    #[serde(default)]
    pub pr: PrRulesDto,
    /// Scripts that must pass before the run starts.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_start: Vec<String>,
    /// Scripts that must pass before the run may finish.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub before_done: Vec<String>,
}

impl GuardrailsDto {
    /// Whether nothing is set (and so nothing is sent).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

impl From<&Guardrails> for GuardrailsDto {
    fn from(g: &Guardrails) -> Self {
        let texts = |items: Vec<&str>| items.into_iter().map(str::to_owned).collect();
        Self {
            commands: CommandRulesDto {
                allow: texts(
                    g.commands
                        .allow
                        .iter()
                        .map(CommandPattern::as_str)
                        .collect(),
                ),
                deny: texts(g.commands.deny.iter().map(CommandPattern::as_str).collect()),
            },
            network: NetworkRulesDto {
                allow: texts(g.network.allow.iter().map(HostPattern::as_str).collect()),
            },
            limits: GuardLimitsDto {
                minutes: g.limits.minutes,
                tokens: g.limits.tokens,
            },
            pr: PrRulesDto {
                max_lines: g.pr.max_lines,
                protected_paths: texts(
                    g.pr.protected_paths
                        .iter()
                        .map(PathPattern::as_str)
                        .collect(),
                ),
            },
            before_start: texts(g.before_start.iter().map(GuardScript::as_str).collect()),
            before_done: texts(g.before_done.iter().map(GuardScript::as_str).collect()),
        }
    }
}

/// Parses every entry of a list, naming the field and the index of a bad one.
fn parse_list<T>(
    field: &str,
    items: &[String],
    parse: impl Fn(&str) -> Result<T, DomainError>,
) -> Result<Vec<T>, DomainError> {
    items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            parse(item).map_err(|error| DomainError::Invalid(format!("{field}[{index}]: {error}")))
        })
        .collect()
}

impl TryFrom<GuardrailsDto> for Guardrails {
    type Error = DomainError;

    /// The validated, normalized guardrails; the error names the field (and the index in a list)
    /// and the bad value.
    fn try_from(dto: GuardrailsDto) -> Result<Self, DomainError> {
        let guardrails = Self {
            commands: CommandRules {
                allow: parse_list(
                    "guardrails.commands.allow",
                    &dto.commands.allow,
                    CommandPattern::new,
                )?,
                deny: parse_list(
                    "guardrails.commands.deny",
                    &dto.commands.deny,
                    CommandPattern::new,
                )?,
            },
            network: NetworkRules {
                allow: parse_list(
                    "guardrails.network.allow",
                    &dto.network.allow,
                    HostPattern::new,
                )?,
            },
            limits: GuardLimits {
                minutes: dto.limits.minutes,
                tokens: dto.limits.tokens,
            },
            pr: PrRules {
                max_lines: dto.pr.max_lines,
                protected_paths: parse_list(
                    "guardrails.pr.protected_paths",
                    &dto.pr.protected_paths,
                    PathPattern::new,
                )?,
            },
            before_start: parse_list(
                "guardrails.before_start",
                &dto.before_start,
                GuardScript::new,
            )?,
            before_done: parse_list("guardrails.before_done", &dto.before_done, GuardScript::new)?,
        };
        guardrails.validate()?;
        Ok(guardrails.normalized())
    }
}

/// How an agent talks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TalkDto {
    /// Whether the agent can be talked to.
    #[serde(default)]
    pub enabled: bool,
    /// The model of its conversation turns; the agent's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// The reasoning effort of its turns; the agent's own when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// The tokens a conversation may spend; the default budget when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_tokens: Option<u64>,
}

impl TalkDto {
    /// The dto of the talk config and settings of an agent.
    #[must_use]
    pub fn of(talk: &TalkConfig, settings: &TalkSettings) -> Self {
        Self {
            enabled: talk.enabled,
            model: settings.model.clone(),
            effort: settings.effort.clone(),
            budget_tokens: settings.budget_tokens,
        }
    }

    /// The talk config it carries.
    #[must_use]
    pub fn config(&self) -> TalkConfig {
        TalkConfig {
            enabled: self.enabled,
        }
    }

    /// The talk settings it carries.
    #[must_use]
    pub fn settings(&self) -> TalkSettings {
        TalkSettings {
            model: self.model.clone(),
            effort: self.effort.clone(),
            budget_tokens: self.budget_tokens,
        }
    }
}

/// The sandbox of an agent (T3.7, D153).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SandboxDto {
    /// The image its sandboxes start from; the machine's image when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

impl SandboxDto {
    /// Whether it carries nothing: it is left out of the JSON then.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.image.is_none()
    }
}

/// How an MCP server is reached on the wire (S7).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "transport", rename_all = "lowercase")]
pub enum McpTransportDto {
    /// A command started inside the sandbox.
    Stdio {
        /// The program.
        command: String,
        /// Its arguments.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        args: Vec<String>,
        /// The install command, run once when the pair's sandbox is created.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        install: Option<String>,
    },
    /// A URL.
    Http {
        /// The URL.
        url: String,
    },
}

/// An MCP server an agent declares besides `fogon` (S7, T3.5, D144).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerDto {
    /// Its name.
    pub name: String,
    /// How it is reached.
    #[serde(flatten)]
    pub transport: McpTransportDto,
    /// The secrets (names) it needs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    /// The tools the agent may call.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tools: Vec<String>,
}

impl From<&McpServer> for McpServerDto {
    fn from(server: &McpServer) -> Self {
        Self {
            name: server.name.clone(),
            transport: match &server.transport {
                McpTransport::Stdio {
                    command,
                    args,
                    install,
                } => McpTransportDto::Stdio {
                    command: command.clone(),
                    args: args.clone(),
                    install: install.clone(),
                },
                McpTransport::Http { url } => McpTransportDto::Http { url: url.clone() },
            },
            secrets: server.secrets.iter().map(ToString::to_string).collect(),
            tools: server.tools.clone(),
        }
    }
}

impl TryFrom<McpServerDto> for McpServer {
    type Error = DomainError;

    fn try_from(dto: McpServerDto) -> Result<Self, DomainError> {
        let server = Self {
            name: dto.name,
            transport: match dto.transport {
                McpTransportDto::Stdio {
                    command,
                    args,
                    install,
                } => McpTransport::Stdio {
                    command,
                    args,
                    install,
                },
                McpTransportDto::Http { url } => McpTransport::Http { url },
            },
            secrets: dto
                .secrets
                .iter()
                .map(|name| SecretName::new(name))
                .collect::<Result<_, _>>()?,
            tools: dto.tools,
        };
        server.validate()?;
        Ok(server)
    }
}

/// The servers of a list, checked together (unique names, bounded).
///
/// # Errors
/// [`DomainError::Invalid`] naming the server.
pub fn mcp_servers_from(dtos: Vec<McpServerDto>) -> Result<Vec<McpServer>, DomainError> {
    let servers = dtos
        .into_iter()
        .map(McpServer::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    validate_mcp_servers(&servers)?;
    Ok(servers)
}

/// An agent of a workspace (D138).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentDto {
    /// The workspace it belongs to.
    pub workspace: String,
    /// Its name, unique within the workspace.
    pub name: String,
    /// Its instructions.
    #[serde(default)]
    pub instructions: String,
    /// Its profile.
    pub profile: ProfileDto,
    /// The skills it loads.
    #[serde(default)]
    pub skills: Vec<String>,
    /// The runs of it that may be active at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_parallel_runs: Option<u32>,
    /// How it talks.
    #[serde(default)]
    pub talk: TalkDto,
    /// What the platform enforces around its runs (S8).
    #[serde(default, skip_serializing_if = "GuardrailsDto::is_empty")]
    pub guardrails: GuardrailsDto,
    /// Its sandbox: the image its sandboxes start from.
    #[serde(default, skip_serializing_if = "SandboxDto::is_empty")]
    pub sandbox: SandboxDto,
    /// The MCP servers it declares besides `fogon` (S7).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServerDto>,
    /// How much structure its rendered base prompt carries: `lean` or `guided`; absent: the
    /// legacy profile's, else `lean` (T2.4d).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// Where it may create tickets from a run: `none`, `projects` or `workspace`; absent: the
    /// default of its level (T7.2, D160).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_create: Option<String>,
    /// The template it was created from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// When it was created.
    pub created_at: i64,
    /// When it was last written.
    pub updated_at: i64,
}

impl From<&Agent> for AgentDto {
    fn from(a: &Agent) -> Self {
        Self {
            workspace: a.workspace.to_string(),
            name: a.name.to_string(),
            instructions: a.instructions.clone(),
            profile: ProfileDto::from(&a.profile),
            skills: a.skills.clone(),
            max_parallel_runs: a.max_parallel_runs,
            talk: TalkDto::of(&a.talk, &a.talk_settings),
            guardrails: GuardrailsDto::from(&a.guardrails),
            sandbox: SandboxDto {
                image: a.sandbox_image.clone(),
            },
            mcp_servers: a.mcp_servers.iter().map(McpServerDto::from).collect(),
            harness: a.harness.clone(),
            can_create: a.can_create.map(|c| c.as_str().to_owned()),
            template: a.template.clone(),
            created_at: a.created_at,
            updated_at: a.updated_at,
        }
    }
}

impl TryFrom<AgentDto> for Agent {
    type Error = DomainError;

    fn try_from(dto: AgentDto) -> Result<Self, DomainError> {
        Ok(Self {
            workspace: WorkspaceName::new(&dto.workspace)?,
            name: AgentName::new(&dto.name)?,
            instructions: dto.instructions,
            profile: dto.profile.into(),
            skills: dto.skills,
            max_parallel_runs: dto.max_parallel_runs,
            talk: dto.talk.config(),
            talk_settings: dto.talk.settings(),
            guardrails: dto.guardrails.try_into()?,
            sandbox_image: dto.sandbox.image,
            mcp_servers: mcp_servers_from(dto.mcp_servers)?,
            harness: dto.harness,
            can_create: dto
                .can_create
                .as_deref()
                .map(CanCreate::parse)
                .transpose()?,
            template: dto.template,
            created_at: dto.created_at,
            updated_at: dto.updated_at,
        })
    }
}

/// A repository of a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoDto {
    /// Its URL.
    pub url: String,
    /// Whether it is the home repository.
    #[serde(default)]
    pub home: bool,
}

fn default_workspace() -> String {
    crate::work::domain::DEFAULT_WORKSPACE.to_owned()
}

/// A project with its profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectDto {
    /// Its name.
    pub name: String,
    /// The workspace it belongs to; `default` when an older peer sends none.
    #[serde(default = "default_workspace")]
    pub workspace: String,
    /// The prefix of its ticket keys.
    pub key_prefix: String,
    /// How many runs may be active at once.
    pub max_concurrent_runs: u32,
    /// Its repositories.
    #[serde(default)]
    pub repos: Vec<RepoDto>,
    /// Its agent profile.
    pub profile: ProfileDto,
    /// The agent that takes its tickets unless one names another; absent when it has none (D138).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_agent: Option<String>,
    /// What the platform enforces around every run of the project (S8).
    #[serde(default, skip_serializing_if = "GuardrailsDto::is_empty")]
    pub guardrails: GuardrailsDto,
}

impl From<&Project> for ProjectDto {
    fn from(p: &Project) -> Self {
        Self {
            name: p.name.clone(),
            workspace: p.workspace.to_string(),
            key_prefix: p.key_prefix.as_str().to_owned(),
            max_concurrent_runs: p.max_concurrent_runs,
            repos: p
                .repos
                .iter()
                .map(|repo| RepoDto {
                    url: repo.url.clone(),
                    home: repo.home,
                })
                .collect(),
            profile: ProfileDto::from(&p.profile),
            default_agent: p.default_agent.as_ref().map(ToString::to_string),
            guardrails: GuardrailsDto::from(&p.guardrails),
        }
    }
}

impl TryFrom<ProjectDto> for Project {
    type Error = DomainError;

    fn try_from(dto: ProjectDto) -> Result<Self, DomainError> {
        let profile = AgentProfile::from(dto.profile);
        let mut project = Project::new(&dto.name, KeyPrefix::new(&dto.key_prefix)?, profile)
            .in_workspace(WorkspaceName::new(&dto.workspace)?);
        project.guardrails = dto.guardrails.try_into()?;
        project.max_concurrent_runs = dto.max_concurrent_runs.max(1);
        project.default_agent = dto
            .default_agent
            .as_deref()
            .map(AgentName::new)
            .transpose()?;
        project.repos = dto
            .repos
            .into_iter()
            .map(|repo| Repo {
                url: repo.url,
                home: repo.home,
            })
            .collect();
        Ok(project)
    }
}

/// What a ticket delivered.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultDto {
    /// The summary.
    pub summary: String,
    /// The pull requests.
    #[serde(default)]
    pub pull_requests: Vec<String>,
}

/// The provider session a ticket resumes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionDto {
    /// The provider's id.
    pub id: String,
    /// The runtime where it lives.
    pub runtime: String,
}

/// A ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TicketDto {
    /// Its id.
    pub id: String,
    /// Its project.
    pub project: String,
    /// Its key (`FOGO-3`).
    pub key: String,
    /// Its title.
    pub title: String,
    /// Its description.
    pub description: String,
    /// Its state.
    pub status: String,
    /// What it delivered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ResultDto>,
    /// Its provider session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<SessionDto>,
    /// The agent that works on it; absent from an older peer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// Where it came from (`chat`, `cli`, `api`, `conversation`).
    pub origin: String,
    /// How many thread messages the agent has seen.
    pub consumed_messages: u32,
    /// The conversation whose confirmed proposal made it; absent for any other ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// The key of the workspace ticket it is a child of (S5); absent for a ticket with no parent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// The agent and run that made it, when an agent did (origin `agent`, T7.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation: Option<CreationDto>,
    /// When it was created.
    pub created_at: i64,
    /// When it last changed.
    pub updated_at: i64,
    /// Its revision.
    pub rev: u64,
}

/// Who made a ticket when an agent did, on the wire (T7.2, D160).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreationDto {
    /// The agent that made it.
    pub agent: String,
    /// The run it made it from.
    pub run: String,
    /// How deep in a chain of tickets made by agents it is.
    pub depth: u32,
}

impl From<&Creation> for CreationDto {
    fn from(creation: &Creation) -> Self {
        Self {
            agent: creation.agent.to_string(),
            run: creation.run.to_string(),
            depth: creation.depth,
        }
    }
}

impl TryFrom<CreationDto> for Creation {
    type Error = DomainError;

    fn try_from(dto: CreationDto) -> Result<Self, DomainError> {
        Ok(Self {
            agent: AgentName::new(&dto.agent)?,
            run: RunId::new(dto.run),
            depth: dto.depth,
        })
    }
}

impl From<&Ticket> for TicketDto {
    fn from(t: &Ticket) -> Self {
        Self {
            id: t.id.to_string(),
            project: t.project.clone(),
            key: t.key.to_string(),
            title: t.title.clone(),
            description: t.description.clone(),
            status: t.status.as_str().to_owned(),
            result: t.result.as_ref().map(|r| ResultDto {
                summary: r.summary.clone(),
                pull_requests: r.pull_requests.clone(),
            }),
            session: t.session.as_ref().map(|s| SessionDto {
                id: s.id.clone(),
                runtime: s.runtime.clone(),
            }),
            agent: t.agent.as_ref().map(ToString::to_string),
            origin: t.origin.as_str().to_owned(),
            consumed_messages: t.consumed_messages,
            conversation: t.conversation.as_ref().map(ToString::to_string),
            parent: t.parent.as_ref().map(ToString::to_string),
            creation: t.creation.as_ref().map(CreationDto::from),
            created_at: t.created_at,
            updated_at: t.updated_at,
            rev: t.rev,
        }
    }
}

impl TryFrom<TicketDto> for Ticket {
    type Error = DomainError;

    fn try_from(dto: TicketDto) -> Result<Self, DomainError> {
        Ok(Self {
            id: TicketId::new(dto.id),
            project: dto.project,
            key: dto.key.parse()?,
            title: dto.title,
            description: dto.description,
            status: dto.status.parse::<TicketStatus>()?,
            result: dto.result.map(|r| TicketResult {
                summary: r.summary,
                pull_requests: r.pull_requests,
            }),
            session: dto.session.map(|s| TicketSession {
                id: s.id,
                runtime: s.runtime,
            }),
            agent: dto.agent.as_deref().map(AgentName::new).transpose()?,
            origin: Origin::parse(&dto.origin)?,
            consumed_messages: dto.consumed_messages,
            conversation: dto.conversation.map(ConversationId::new),
            parent: dto.parent.as_deref().map(str::parse).transpose()?,
            creation: dto.creation.map(Creation::try_from).transpose()?,
            created_at: dto.created_at,
            updated_at: dto.updated_at,
            rev: dto.rev,
        })
    }
}

/// A workspace ticket (S5, D142) with its children, on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceTicketDto {
    /// Its id.
    pub id: String,
    /// Its workspace.
    pub workspace: String,
    /// Its key (`ACME-3`).
    pub key: String,
    /// Its title.
    pub title: String,
    /// Its description.
    pub description: String,
    /// Its state: derived from its children when it has any, else the stored one.
    pub status: String,
    /// Where it came from (`chat`, `cli`, `api`, `conversation`).
    pub origin: String,
    /// The conversation whose confirmed proposal made it; absent for any other ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// The agent and run that made it, when an agent did (origin `agent`, T7.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation: Option<CreationDto>,
    /// Its children (project tickets), oldest first.
    #[serde(default)]
    pub children: Vec<TicketDto>,
    /// When it was created.
    pub created_at: i64,
    /// When it last changed.
    pub updated_at: i64,
    /// Its revision.
    pub rev: u64,
}

impl From<&WorkspaceTicketView> for WorkspaceTicketDto {
    fn from(view: &WorkspaceTicketView) -> Self {
        let t = &view.ticket;
        Self {
            id: t.id.to_string(),
            workspace: t.workspace.to_string(),
            key: t.key.to_string(),
            title: t.title.clone(),
            description: t.description.clone(),
            status: view.status.as_str().to_owned(),
            origin: t.origin.as_str().to_owned(),
            conversation: t.conversation.as_ref().map(ToString::to_string),
            creation: t.creation.as_ref().map(CreationDto::from),
            children: view.children.iter().map(TicketDto::from).collect(),
            created_at: t.created_at,
            updated_at: t.updated_at,
            rev: t.rev,
        }
    }
}

impl TryFrom<WorkspaceTicketDto> for WorkspaceTicketView {
    type Error = DomainError;

    fn try_from(dto: WorkspaceTicketDto) -> Result<Self, DomainError> {
        let status = dto.status.parse::<TicketStatus>()?;
        Ok(Self {
            ticket: WorkspaceTicket {
                id: TicketId::new(dto.id),
                workspace: WorkspaceName::new(&dto.workspace)?,
                key: dto.key.parse()?,
                title: dto.title,
                description: dto.description,
                // The wire carries the derived state; the stored one is the server's business.
                status,
                origin: Origin::parse(&dto.origin)?,
                conversation: dto.conversation.map(ConversationId::new),
                creation: dto.creation.map(Creation::try_from).transpose()?,
                created_at: dto.created_at,
                updated_at: dto.updated_at,
                rev: dto.rev,
            },
            status,
            children: dto
                .children
                .into_iter()
                .map(Ticket::try_from)
                .collect::<Result<_, _>>()?,
        })
    }
}

/// The body of `POST /v1/workspaces/{ws}/workspace-tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateWorkspaceTicketBody {
    /// The title.
    pub title: String,
    /// The description.
    #[serde(default)]
    pub description: String,
    /// Where it came from (`cli` when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// The body of `PATCH /v1/workspaces/{ws}`: the prefix of the workspace's own tickets (`null`
/// clears it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetWorkspacePrefixBody {
    /// The prefix, 2 to 6 characters of `A-Z0-9`, or none.
    pub key_prefix: Option<String>,
}

/// A message of a thread.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MessageDto {
    /// Its id.
    pub id: String,
    /// Its ticket's id.
    pub ticket: String,
    /// Its place in the thread, from 1.
    pub seq: u32,
    /// `human` or `agent`.
    pub author: String,
    /// The text.
    pub text: String,
    /// The id the client posted it with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submission_id: Option<String>,
    /// When.
    pub created_at: i64,
}

impl From<&Message> for MessageDto {
    fn from(m: &Message) -> Self {
        Self {
            id: m.id.to_string(),
            ticket: m.ticket.to_string(),
            seq: m.seq,
            author: m.author.as_str().to_owned(),
            text: m.text.clone(),
            submission_id: m.submission_id.clone(),
            created_at: m.created_at,
        }
    }
}

impl TryFrom<MessageDto> for Message {
    type Error = DomainError;

    fn try_from(dto: MessageDto) -> Result<Self, DomainError> {
        Ok(Self {
            id: MessageId::new(dto.id),
            ticket: TicketId::new(dto.ticket),
            seq: dto.seq,
            author: Author::parse(&dto.author)?,
            text: dto.text,
            submission_id: dto.submission_id,
            created_at: dto.created_at,
        })
    }
}

/// The tokens of a run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UsageDto {
    /// Input tokens.
    #[serde(default)]
    pub input_tokens: u64,
    /// Output tokens.
    #[serde(default)]
    pub output_tokens: u64,
    /// Cache read tokens.
    #[serde(default)]
    pub cache_read_tokens: u64,
    /// Cache creation tokens.
    #[serde(default)]
    pub cache_creation_tokens: u64,
}

impl From<&RunUsage> for UsageDto {
    fn from(u: &RunUsage) -> Self {
        Self {
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            cache_read_tokens: u.cache_read_tokens,
            cache_creation_tokens: u.cache_creation_tokens,
        }
    }
}

impl From<UsageDto> for RunUsage {
    fn from(u: UsageDto) -> Self {
        Self {
            input_tokens: u.input_tokens,
            output_tokens: u.output_tokens,
            cache_read_tokens: u.cache_read_tokens,
            cache_creation_tokens: u.cache_creation_tokens,
        }
    }
}

/// Why a run failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FailureDto {
    /// A short code.
    pub code: String,
    /// A short text.
    pub text: String,
}

/// What a run needs of a runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequirementsDto {
    /// The provider.
    pub provider: String,
    /// The runtime by name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    /// The label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// A lease.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeaseDto {
    /// The runtime that holds it.
    pub runtime: String,
    /// When it lapses.
    pub expires_at: i64,
    /// The last heartbeat.
    pub last_heartbeat: i64,
}

impl From<&Lease> for LeaseDto {
    fn from(l: &Lease) -> Self {
        Self {
            runtime: l.runtime.clone(),
            expires_at: l.expires_at,
            last_heartbeat: l.last_heartbeat,
        }
    }
}

impl From<LeaseDto> for Lease {
    fn from(l: LeaseDto) -> Self {
        Self {
            runtime: l.runtime,
            expires_at: l.expires_at,
            last_heartbeat: l.last_heartbeat,
        }
    }
}

/// A run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunDto {
    /// Its id.
    pub id: String,
    /// Its ticket's id.
    pub ticket: String,
    /// Its project.
    pub project: String,
    /// Which attempt it is.
    pub attempt: u32,
    /// Its state.
    pub status: String,
    /// What it needs of a runtime.
    pub requirements: RequirementsDto,
    /// Whether a lost run is retried.
    pub retry_lost: bool,
    /// The minutes it may take.
    pub max_minutes: u32,
    /// The runtime that took it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<String>,
    /// Its lease.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease: Option<LeaseDto>,
    /// Whether a person asked to stop it.
    pub cancel_requested: bool,
    /// The session it resumed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_in: Option<String>,
    /// The session it produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_out: Option<String>,
    /// The last thread message it covers.
    pub messages_to: u32,
    /// Its tokens.
    pub usage: UsageDto,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<FailureDto>,
    /// When it was queued.
    pub queued_at: i64,
    /// When it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<i64>,
    /// When it ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_at: Option<i64>,
    /// Its revision.
    pub rev: u64,
    /// The conversation it is a turn of (T5.2); absent for the run of a ticket and from an older
    /// orchestrator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub conversation: Option<String>,
    /// The agent the run was queued for (L51, D154); absent from an older orchestrator and for a
    /// run that belongs to no agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
}

impl From<&Run> for RunDto {
    fn from(r: &Run) -> Self {
        Self {
            id: r.id.to_string(),
            ticket: r.ticket.to_string(),
            project: r.project.clone(),
            attempt: r.attempt,
            status: r.status.as_str().to_owned(),
            requirements: RequirementsDto {
                provider: r.requirements.provider.clone(),
                runtime: r.requirements.runtime.clone(),
                label: r.requirements.label.clone(),
            },
            retry_lost: r.retry_lost,
            max_minutes: r.max_minutes,
            runtime: r.runtime.clone(),
            lease: r.lease.as_ref().map(LeaseDto::from),
            cancel_requested: r.cancel_requested,
            session_in: r.session_in.clone(),
            session_out: r.session_out.clone(),
            messages_to: r.messages_to,
            usage: UsageDto::from(&r.usage),
            failure: r.failure.as_ref().map(|f| FailureDto {
                code: f.code.clone(),
                text: f.text.clone(),
            }),
            queued_at: r.queued_at,
            started_at: r.started_at,
            finished_at: r.finished_at,
            rev: r.rev,
            conversation: r.conversation.as_ref().map(ToString::to_string),
            agent: r.agent.as_ref().map(ToString::to_string),
        }
    }
}

impl TryFrom<RunDto> for Run {
    type Error = DomainError;

    fn try_from(dto: RunDto) -> Result<Self, DomainError> {
        Ok(Self {
            id: RunId::new(dto.id),
            ticket: TicketId::new(dto.ticket),
            project: dto.project,
            attempt: dto.attempt,
            status: RunStatus::parse(&dto.status)?,
            requirements: Requirements {
                provider: dto.requirements.provider,
                runtime: dto.requirements.runtime,
                label: dto.requirements.label,
            },
            retry_lost: dto.retry_lost,
            max_minutes: dto.max_minutes,
            runtime: dto.runtime,
            lease: dto.lease.map(Lease::from),
            cancel_requested: dto.cancel_requested,
            session_in: dto.session_in,
            session_out: dto.session_out,
            messages_to: dto.messages_to,
            usage: dto.usage.into(),
            failure: dto.failure.map(|f| Failure {
                code: f.code,
                text: f.text,
            }),
            queued_at: dto.queued_at,
            started_at: dto.started_at,
            finished_at: dto.finished_at,
            rev: dto.rev,
            conversation: dto
                .conversation
                .map(crate::work::domain::ConversationId::new),
            agent: dto.agent.as_deref().map(AgentName::new).transpose()?,
        })
    }
}

/// One event of a run. In a batch the runtime sends, `run` may be left out: the path decides.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventDto {
    /// The run (always present in what the server sends).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// The number in the run's sequence, from 1.
    pub seq: u64,
    /// When.
    pub at: i64,
    /// The kind (`text`, `tool_use`, ...).
    pub kind: String,
    /// The payload text.
    pub payload: String,
    /// Whether the runtime cut it.
    #[serde(default)]
    pub truncated: bool,
}

impl From<&RunEvent> for EventDto {
    fn from(e: &RunEvent) -> Self {
        Self {
            run: Some(e.run.to_string()),
            seq: e.seq,
            at: e.at,
            kind: e.kind.as_str().to_owned(),
            payload: e.payload.clone(),
            truncated: e.truncated,
        }
    }
}

impl EventDto {
    /// The domain event of a run (`run` is the run of the path when the body names none).
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for a kind that does not exist.
    pub fn into_event(self, run: &RunId) -> Result<RunEvent, DomainError> {
        let kind = self
            .kind
            .parse::<EventKind>()
            .map_err(|_| unknown("event kind", &self.kind))?;
        let mut event = RunEvent::new(
            self.run.map_or_else(|| run.clone(), RunId::new),
            self.seq,
            self.at,
            kind,
            &self.payload,
        );
        event.truncated |= self.truncated;
        Ok(event)
    }
}

/// The body of `POST /v1/runs/{run}/events`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventsBatchDto {
    /// The events, in order.
    pub events: Vec<EventDto>,
}

/// The answer to a batch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EventsAckDto {
    /// The last seq stored.
    pub acked_seq: u64,
    /// Whether a person asked to stop the run.
    pub cancel: bool,
}

impl From<&EventsAck> for EventsAckDto {
    fn from(a: &EventsAck) -> Self {
        Self {
            acked_seq: a.acked_seq,
            cancel: a.cancel,
        }
    }
}

impl From<EventsAckDto> for EventsAck {
    fn from(a: EventsAckDto) -> Self {
        Self {
            acked_seq: a.acked_seq,
            cancel: a.cancel,
        }
    }
}

/// The prompt of a turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PromptDto {
    /// The system prompt.
    #[serde(default)]
    pub system: String,
    /// The memory pack.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub memory: Option<String>,
    /// The profile's token limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_tokens: Option<u64>,
    /// What is left of the conversation's token budget (turns only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub budget_tokens: Option<u64>,
}

/// What a claim hands a runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskDto {
    /// The run.
    pub run: RunDto,
    /// Its ticket.
    pub ticket: TicketDto,
    /// Its project, with the profile of the agent that runs the ticket.
    pub project: ProjectDto,
    /// The agent that runs it; absent from an older orchestrator.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    /// The messages the agent has not seen.
    pub messages: Vec<MessageDto>,
    /// The session to resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// The lease.
    pub lease: LeaseDto,
    /// The prompt.
    pub prompt: PromptDto,
    /// The effective guardrails of the run; absent from an older orchestrator.
    #[serde(default, skip_serializing_if = "GuardrailsDto::is_empty")]
    pub guardrails: GuardrailsDto,
    /// The image the agent's sandbox starts from; absent: the machine's image (or an older
    /// orchestrator).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_image: Option<String>,
    /// The MCP servers of the run's agent besides `fogon`; absent from an older orchestrator.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServerDto>,
}

impl From<&RunTask> for TaskDto {
    fn from(t: &RunTask) -> Self {
        Self {
            run: RunDto::from(&t.run),
            ticket: TicketDto::from(&t.ticket),
            project: ProjectDto::from(&t.project),
            agent: t.agent.as_ref().map(ToString::to_string),
            messages: t.messages.iter().map(MessageDto::from).collect(),
            session: t.session.clone(),
            lease: LeaseDto::from(&t.lease),
            prompt: PromptDto {
                system: t.prompt.system.clone(),
                memory: t.prompt.memory.clone(),
                max_tokens: t.prompt.max_tokens,
                budget_tokens: t.prompt.budget_tokens,
            },
            guardrails: GuardrailsDto::from(&t.guardrails),
            sandbox_image: t.sandbox_image.clone(),
            mcp_servers: t.mcp_servers.iter().map(McpServerDto::from).collect(),
        }
    }
}

impl TryFrom<TaskDto> for RunTask {
    type Error = DomainError;

    fn try_from(dto: TaskDto) -> Result<Self, DomainError> {
        // The image reaches `sbx create -t`: the runtime checks it too, whoever sent it.
        if let Some(image) = &dto.sandbox_image {
            crate::work::domain::validate_sandbox_image(image)?;
        }
        Ok(Self {
            run: dto.run.try_into()?,
            ticket: dto.ticket.try_into()?,
            project: dto.project.try_into()?,
            agent: dto.agent.as_deref().map(AgentName::new).transpose()?,
            messages: dto
                .messages
                .into_iter()
                .map(Message::try_from)
                .collect::<Result<_, _>>()?,
            session: dto.session,
            lease: dto.lease.into(),
            prompt: PromptPack {
                system: dto.prompt.system,
                memory: dto.prompt.memory,
                max_tokens: dto.prompt.max_tokens,
                budget_tokens: dto.prompt.budget_tokens,
            },
            guardrails: dto.guardrails.try_into()?,
            sandbox_image: dto.sandbox_image,
            mcp_servers: mcp_servers_from(dto.mcp_servers)?,
        })
    }
}

/// The body of `POST /v1/runtime/claim`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClaimBody {
    /// How many more runs the runtime can take.
    pub free_slots: u32,
    /// Whether the runtime runs conversation turns; an older runtime omits it (false).
    #[serde(default)]
    pub talk: bool,
}

/// The answer to a heartbeat.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatDto {
    /// Runs whose lease was renewed.
    pub renewed: Vec<String>,
    /// Runs to stop.
    pub cancel: Vec<String>,
    /// Runs the runtime lost.
    pub lost: Vec<String>,
}

impl From<&HeartbeatReply> for HeartbeatDto {
    fn from(r: &HeartbeatReply) -> Self {
        let names = |ids: &[RunId]| ids.iter().map(ToString::to_string).collect();
        Self {
            renewed: names(&r.renewed),
            cancel: names(&r.cancel),
            lost: names(&r.lost),
        }
    }
}

impl From<HeartbeatDto> for HeartbeatReply {
    fn from(r: HeartbeatDto) -> Self {
        let ids = |names: Vec<String>| names.into_iter().map(RunId::new).collect();
        Self {
            renewed: ids(r.renewed),
            cancel: ids(r.cancel),
            lost: ids(r.lost),
        }
    }
}

/// The body of `POST /v1/runs/{run}/complete`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompletionDto {
    /// `succeeded`, `failed` or `cancelled`.
    pub status: String,
    /// The tokens it used.
    #[serde(default)]
    pub usage: UsageDto,
    /// The session it produced.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Why it failed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<FailureDto>,
    /// What the agent delivered: `done`, `review` or `blocked`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delivered: Option<String>,
    /// The result for the ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ResultDto>,
}

impl From<&Completion> for CompletionDto {
    fn from(c: &Completion) -> Self {
        Self {
            status: c.outcome.status.as_str().to_owned(),
            usage: UsageDto::from(&c.outcome.usage),
            session: c.outcome.session.clone(),
            failure: c.outcome.failure.as_ref().map(|f| FailureDto {
                code: f.code.clone(),
                text: f.text.clone(),
            }),
            delivered: c.delivered.map(|d| {
                match d {
                    TicketOutcome::Done => "done",
                    TicketOutcome::Review => "review",
                    TicketOutcome::Blocked => "blocked",
                }
                .to_owned()
            }),
            result: c.result.as_ref().map(|r| ResultDto {
                summary: r.summary.clone(),
                pull_requests: r.pull_requests.clone(),
            }),
        }
    }
}

impl TryFrom<CompletionDto> for Completion {
    type Error = DomainError;

    fn try_from(dto: CompletionDto) -> Result<Self, DomainError> {
        let status = RunStatus::parse(&dto.status)?;
        if !matches!(
            status,
            RunStatus::Succeeded | RunStatus::Failed | RunStatus::Cancelled
        ) {
            return Err(unknown("completion status", &dto.status));
        }
        let delivered = match dto.delivered.as_deref() {
            None => None,
            Some("done") => Some(TicketOutcome::Done),
            Some("review") => Some(TicketOutcome::Review),
            Some("blocked") => Some(TicketOutcome::Blocked),
            Some(other) => return Err(unknown("outcome", other)),
        };
        Ok(Self {
            outcome: Outcome {
                status,
                usage: dto.usage.into(),
                session: dto.session,
                failure: dto.failure.map(|f| Failure {
                    code: f.code,
                    text: f.text,
                }),
            },
            delivered,
            result: dto.result.map(|r| TicketResult {
                summary: r.summary,
                pull_requests: r.pull_requests,
            }),
        })
    }
}

/// The projects and counters of `GET /v1/stats`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectStatsDto {
    /// The project.
    pub project: String,
    /// Its runs.
    pub runs: u64,
    /// Runs by state.
    pub by_status: std::collections::BTreeMap<String, u64>,
    /// Their tokens.
    pub usage: UsageDto,
}

impl From<&super::ProjectStats> for ProjectStatsDto {
    fn from(s: &super::ProjectStats) -> Self {
        Self {
            project: s.project.clone(),
            runs: s.runs,
            by_status: s.by_status.clone(),
            usage: UsageDto::from(&s.usage),
        }
    }
}

/// The body of `POST /v1/projects/{project}/tickets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTicketBody {
    /// The title.
    pub title: String,
    /// The description.
    #[serde(default)]
    pub description: String,
    /// Where it came from (`cli` when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// Whether to send it to work now (`backlog` otherwise).
    #[serde(default)]
    pub send_to_work: bool,
    /// The key of the workspace ticket it is a child of (S5); a workspace ticket of its own
    /// workspace, never a project ticket.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
}

/// The body of `POST /v1/tickets/{key}/messages` and of the first message of a ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostMessageBody {
    /// The text.
    pub text: String,
    /// A key that makes the post idempotent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submission_id: Option<String>,
    /// Where it came from (`chat` when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// The body of `POST /v1/projects/{project}/messages`: a message that may create the ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StartThreadBody {
    /// The text.
    pub text: String,
    /// A key that makes the post idempotent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submission_id: Option<String>,
    /// Where it came from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// The answer to a posted message or a created ticket.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostedDto {
    /// The ticket.
    pub ticket: TicketDto,
    /// The message (absent for a ticket created without one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<MessageDto>,
    /// The run queued.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<RunDto>,
    /// Whether the ticket was created.
    pub created: bool,
    /// Whether this answer repeats an earlier post.
    pub replayed: bool,
}

/// The body of `PATCH /v1/tickets/{key}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoveTicketBody {
    /// The state to move to.
    pub status: String,
}

/// The body of `POST /v1/runtimes/register`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisterBody {
    /// The runtime's name.
    pub name: String,
    /// Its labels.
    #[serde(default)]
    pub labels: Vec<String>,
    /// Its providers.
    pub providers: Vec<String>,
    /// Its launchers.
    #[serde(default)]
    pub launchers: Vec<String>,
    /// How many runs at once.
    pub capacity: u32,
    /// Its public `age` key, which clients encrypt its secrets to (S6).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
}

/// The answer to a registration.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegisteredDto {
    /// The runtime's id.
    pub runtime_id: String,
    /// Its name.
    pub name: String,
    /// Its own token, shown once.
    pub token: String,
    /// How long a lease lasts.
    pub lease_ttl_ms: i64,
    /// How often to send a heartbeat.
    pub heartbeat_ms: i64,
    /// The longest a claim waits.
    pub long_poll_max_ms: u64,
}

impl std::fmt::Debug for RegisteredDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisteredDto")
            .field("runtime_id", &self.runtime_id)
            .field("name", &self.name)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

/// A runtime of the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeDto {
    /// Its id.
    pub id: String,
    /// Its name.
    pub name: String,
    /// Its labels.
    pub labels: Vec<String>,
    /// Its providers.
    pub providers: Vec<String>,
    /// Its launchers.
    pub launchers: Vec<String>,
    /// How many runs at once.
    pub capacity: u32,
    /// When it registered.
    pub registered_at: i64,
    /// The last time it was heard from.
    pub last_seen_at: i64,
    /// Whether it was heard from lately.
    pub online: bool,
    /// Its public `age` key; none until the runtime gives one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public_key: Option<String>,
}

impl From<&super::RuntimeView> for RuntimeDto {
    fn from(v: &super::RuntimeView) -> Self {
        Self {
            id: v.runtime.id.clone(),
            name: v.runtime.name.clone(),
            labels: v.runtime.labels.clone(),
            providers: v.runtime.providers.clone(),
            launchers: v.runtime.launchers.clone(),
            capacity: v.runtime.capacity,
            registered_at: v.runtime.registered_at,
            last_seen_at: v.runtime.last_seen_at,
            online: v.online,
            public_key: v.runtime.public_key.clone(),
        }
    }
}

/// The body of `PUT /v1/runtime/key`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutKeyBody {
    /// The runtime's public `age` key.
    pub public_key: String,
}

/// The body of `PUT /v1/secrets/{scope}/{name}`: the secret encrypted to each runtime that may
/// read it. There is no plaintext field: the orchestrator never takes one.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutSecretBody {
    /// Runtime name to its armored `age` ciphertext.
    pub ciphertexts: std::collections::BTreeMap<String, String>,
}

impl std::fmt::Debug for PutSecretBody {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PutSecretBody")
            .field("runtimes", &self.ciphertexts.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// A secret as the lists show it: never a ciphertext.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretDto {
    /// What it belongs to: `agent:<name>` or `project:<name>`.
    pub scope: String,
    /// Its name (the variable of the run).
    pub name: String,
    /// The runtimes that can decrypt it.
    pub runtimes: Vec<String>,
    /// When it was first stored, Unix milliseconds.
    pub created_at: i64,
    /// When it was last written.
    pub updated_at: i64,
}

impl From<&crate::work::domain::SecretSummary> for SecretDto {
    fn from(secret: &crate::work::domain::SecretSummary) -> Self {
        Self {
            scope: secret.scope.to_string(),
            name: secret.name.to_string(),
            runtimes: secret.runtimes.clone(),
            created_at: secret.created_at,
            updated_at: secret.updated_at,
        }
    }
}

/// A secret of a run as the asking runtime gets it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunSecretDto {
    /// What it belongs to: `agent:<name>` or `project:<name>`.
    pub scope: String,
    /// Its name.
    pub name: String,
    /// The runtime's own armored ciphertext; null when the secret was not encrypted to it.
    pub ciphertext: Option<String>,
}

impl std::fmt::Debug for RunSecretDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RunSecretDto")
            .field("scope", &self.scope)
            .field("name", &self.name)
            .field("has_ciphertext", &self.ciphertext.is_some())
            .finish()
    }
}

impl From<&crate::work::domain::RunSecret> for RunSecretDto {
    fn from(secret: &crate::work::domain::RunSecret) -> Self {
        Self {
            scope: secret.scope.to_string(),
            name: secret.name.to_string(),
            ciphertext: secret.ciphertext.clone(),
        }
    }
}

impl TryFrom<RunSecretDto> for crate::work::domain::RunSecret {
    type Error = DomainError;

    fn try_from(dto: RunSecretDto) -> Result<Self, DomainError> {
        Ok(Self {
            scope: crate::work::domain::SecretScope::parse(&dto.scope)?,
            name: crate::work::domain::SecretName::new(&dto.name)?,
            ciphertext: dto.ciphertext,
        })
    }
}

/// A workspace on the wire.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceDto {
    /// Its name.
    pub name: String,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
    /// The prefix of its own tickets (S5); absent until one is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_prefix: Option<String>,
}

impl From<&crate::work::domain::Workspace> for WorkspaceDto {
    fn from(workspace: &crate::work::domain::Workspace) -> Self {
        Self {
            name: workspace.name.to_string(),
            created_at: workspace.created_at,
            key_prefix: workspace
                .key_prefix
                .as_ref()
                .map(|prefix| prefix.as_str().to_owned()),
        }
    }
}

/// The body of `POST /v1/workspaces`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateWorkspaceBody {
    /// The new workspace's name.
    pub name: String,
    /// The prefix of its own tickets (S5); none leaves the workspace without tickets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_prefix: Option<String>,
}

/// The body of `POST /v1/tokens`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateTokenBody {
    /// A name for people.
    pub label: String,
    /// Whether the token also manages tokens.
    #[serde(default)]
    pub admin: bool,
}

/// The body of `POST /v1/runtimes/tokens`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateRegistrationBody {
    /// A name for people.
    pub label: String,
    /// How long it stays usable, in seconds (an hour when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ttl_seconds: Option<u32>,
}

/// An entry of the audit trail (S3): who did what, where and how it ended. It never carries a
/// request body or a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditEntryDto {
    /// Its position in the log: pass the last one of a page as `before` for the next.
    pub id: u64,
    /// When, Unix milliseconds.
    pub at: i64,
    /// The workspace; null for an operator-level action.
    pub workspace: Option<String>,
    /// `operator`, `admin`, `member`, `runtime` or `registration`.
    pub actor_kind: String,
    /// The actor's id (a token's).
    pub actor_id: String,
    /// The actor's label.
    pub actor_label: String,
    /// What was done (`agent.create`).
    pub action: String,
    /// On what (an agent's name, a ticket key).
    pub subject: String,
    /// `ok` or `refused`.
    pub outcome: String,
    /// The HTTP status of a refused request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<u16>,
}

impl From<&AuditEntry> for AuditEntryDto {
    fn from(entry: &AuditEntry) -> Self {
        let (outcome, status) = match entry.outcome {
            AuditOutcome::Ok => ("ok", None),
            AuditOutcome::Refused(status) => ("refused", Some(status)),
        };
        Self {
            id: entry.id,
            at: entry.at,
            workspace: entry.workspace.as_ref().map(ToString::to_string),
            actor_kind: entry.actor.kind.as_str().to_owned(),
            actor_id: entry.actor.id.clone(),
            actor_label: entry.actor.label.clone(),
            action: entry.action.clone(),
            subject: entry.subject.clone(),
            outcome: outcome.to_owned(),
            status,
        }
    }
}

/// A token just issued.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenDto {
    /// Its id.
    pub id: String,
    /// Its kind.
    pub kind: String,
    /// Its label.
    pub label: String,
    /// The secret, shown once.
    pub token: String,
    /// When it was issued.
    pub created_at: i64,
    /// When it stops working.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<i64>,
}

impl std::fmt::Debug for TokenDto {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenDto")
            .field("id", &self.id)
            .field("kind", &self.kind)
            .field("token", &"***")
            .finish_non_exhaustive()
    }
}

impl From<&super::IssuedToken> for TokenDto {
    fn from(t: &super::IssuedToken) -> Self {
        Self {
            id: t.record.id.clone(),
            kind: t.record.kind.as_str().to_owned(),
            label: t.record.label.clone(),
            token: t.secret.clone(),
            created_at: t.record.created_at,
            expires_at: t.record.expires_at,
        }
    }
}

impl From<&ClaimRequest> for ClaimBody {
    fn from(r: &ClaimRequest) -> Self {
        Self {
            free_slots: r.free_slots,
            talk: r.talk,
        }
    }
}

/// An agent template on the wire (S12): what a person picks from when creating an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentTemplateDto {
    /// Its name.
    pub name: String,
    /// What it is for.
    pub description: String,
}

impl From<&crate::work::domain::AgentTemplate> for AgentTemplateDto {
    fn from(template: &crate::work::domain::AgentTemplate) -> Self {
        Self {
            name: template.name.clone(),
            description: template.description.clone(),
        }
    }
}

/// The body of `POST /agents`: a name, and what replaces what the template gives (S12).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreateAgentBody {
    /// The new agent's name, unique within the workspace.
    pub name: String,
    /// The template to start from; the generic one when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub template: Option<String>,
    /// Instructions instead of the template's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
    /// A profile instead of the template's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<ProfileDto>,
    /// A provider instead of the profile's (the template's, or `profile`'s).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    /// A model instead of the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// A reasoning effort instead of the profile's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    /// Skills instead of the template's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skills: Option<Vec<String>>,
    /// The runs of it that may be active at once, instead of the template's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_parallel_runs: Option<u32>,
    /// How it talks, instead of the template's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub talk: Option<TalkDto>,
    /// Guardrails instead of the template's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guardrails: Option<GuardrailsDto>,
    /// The sandbox image of the agent (the template has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxDto>,
    /// The MCP servers of the agent (the template has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mcp_servers: Option<Vec<McpServerDto>>,
    /// The harness of the agent: `lean` or `guided` (the template has none).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// Where the agent may create tickets from a run (the template has none: the default of its
    /// level).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_create: Option<String>,
}

impl CreateAgentBody {
    /// What the body replaces of its template.
    ///
    /// # Errors
    /// [`DomainError`] naming the field and the value of a bad guardrail.
    pub fn overrides(&self) -> Result<super::AgentOverrides, DomainError> {
        Ok(super::AgentOverrides {
            instructions: self.instructions.clone(),
            skills: self.skills.clone(),
            profile: self.profile.clone().map(AgentProfile::from),
            provider: self.provider.clone(),
            model: self.model.clone(),
            effort: self.effort.clone(),
            max_parallel_runs: self.max_parallel_runs,
            talk: self.talk.as_ref().map(TalkDto::config),
            talk_settings: self.talk.as_ref().map(TalkDto::settings),
            sandbox_image: self.sandbox.as_ref().and_then(|s| s.image.clone()),
            mcp_servers: self.mcp_servers.clone().map(mcp_servers_from).transpose()?,
            harness: self.harness.clone(),
            can_create: self
                .can_create
                .as_deref()
                .map(CanCreate::parse)
                .transpose()?,
            guardrails: self
                .guardrails
                .clone()
                .map(Guardrails::try_from)
                .transpose()?,
        })
    }
}

/// The body of `PUT /agents/{agent}`: the whole agent but for what the server owns. `template`,
/// the times and the workspace are accepted and ignored (an edit never changes the template).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutAgentBody {
    /// The agent's name; it must be the path's.
    pub name: String,
    /// Its instructions.
    #[serde(default)]
    pub instructions: String,
    /// Its profile.
    pub profile: ProfileDto,
    /// The skills it loads.
    #[serde(default)]
    pub skills: Vec<String>,
    /// The runs of it that may be active at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_parallel_runs: Option<u32>,
    /// How it talks.
    #[serde(default)]
    pub talk: TalkDto,
    /// What the platform enforces around its runs (S8).
    #[serde(default, skip_serializing_if = "GuardrailsDto::is_empty")]
    pub guardrails: GuardrailsDto,
    /// Its sandbox: the image its sandboxes start from.
    #[serde(default, skip_serializing_if = "SandboxDto::is_empty")]
    pub sandbox: SandboxDto,
    /// The MCP servers it declares besides `fogon`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub mcp_servers: Vec<McpServerDto>,
    /// How much structure its rendered base prompt carries: `lean` or `guided`; absent clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<String>,
    /// Where it may create tickets from a run: `none`, `projects` or `workspace`; absent: the
    /// default of its level.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_create: Option<String>,
    /// Ignored.
    #[serde(default, skip_serializing)]
    pub template: Option<String>,
}

impl PutAgentBody {
    /// The agent of `workspace` the body describes. The template and the times are the stored
    /// ones' to keep, so they are left empty here.
    ///
    /// # Errors
    /// [`DomainError`] for an invalid name.
    pub fn into_agent(self, workspace: WorkspaceName) -> Result<Agent, DomainError> {
        let mut agent = Agent::new(
            workspace,
            AgentName::new(&self.name)?,
            self.profile.into(),
            0,
        );
        agent.instructions = self.instructions;
        agent.skills = self.skills;
        agent.max_parallel_runs = self.max_parallel_runs;
        agent.talk = self.talk.config();
        agent.talk_settings = self.talk.settings();
        agent.guardrails = self.guardrails.try_into()?;
        agent.sandbox_image = self.sandbox.image;
        agent.mcp_servers = mcp_servers_from(self.mcp_servers)?;
        agent.harness = self.harness;
        agent.can_create = self
            .can_create
            .as_deref()
            .map(CanCreate::parse)
            .transpose()?;
        Ok(agent)
    }
}

/// The body that names an agent: `PUT /projects/{project}/default-agent` and
/// `PUT /tickets/{key}/agent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentRefBody {
    /// The agent's name.
    pub agent: String,
}

// ---- triggers (S13, D159)

/// A trigger as the API shows it: never its secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TriggerDto {
    /// Its name.
    pub name: String,
    /// Where its events come from (`github`).
    pub source: String,
    /// The agent it wakes.
    pub agent: String,
    /// The project its tickets belong to.
    pub project: String,
    /// The repositories it listens to; none means every one.
    pub repos: Vec<String>,
    /// The events it reacts to.
    pub events: Vec<String>,
    /// The ticket title template.
    pub title: String,
    /// The ticket description template.
    pub body: String,
    /// The path of its webhook on the orchestrator.
    pub webhook_path: String,
    /// When it was created, Unix milliseconds.
    pub created_at: i64,
}

impl From<&Trigger> for TriggerDto {
    fn from(trigger: &Trigger) -> Self {
        Self {
            name: trigger.name.to_string(),
            source: trigger.source.as_str().to_owned(),
            agent: trigger.agent.to_string(),
            project: trigger.project.clone(),
            repos: trigger.repos.clone(),
            events: trigger.events.clone(),
            title: trigger.title.clone(),
            body: trigger.body.clone(),
            webhook_path: format!(
                "/v1/workspaces/{}/triggers/{}/{}",
                trigger.workspace,
                trigger.name,
                trigger.source.as_str()
            ),
            created_at: trigger.created_at,
        }
    }
}

impl TriggerDto {
    /// The trigger of `workspace` this shows.
    ///
    /// # Errors
    /// [`DomainError`] for a trigger the domain would not accept.
    pub fn into_trigger(self, workspace: WorkspaceName) -> Result<Trigger, DomainError> {
        Trigger::new(
            workspace,
            TriggerName::new(&self.name)?,
            TriggerSource::parse(&self.source)?,
            AgentName::new(&self.agent)?,
            &self.project,
            &self.repos,
            &self.events,
            &self.title,
            &self.body,
            self.created_at,
        )
    }
}

impl From<&Trigger> for PutTriggerBody {
    fn from(trigger: &Trigger) -> Self {
        Self {
            source: trigger.source.as_str().to_owned(),
            agent: trigger.agent.to_string(),
            project: trigger.project.clone(),
            repos: trigger.repos.clone(),
            events: trigger.events.clone(),
            title: trigger.title.clone(),
            body: trigger.body.clone(),
        }
    }
}

/// The body of `PUT /triggers/{name}`: the whole configuration of the trigger. Never a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PutTriggerBody {
    /// Where its events come from; only `github`.
    pub source: String,
    /// The agent it wakes.
    pub agent: String,
    /// The project its tickets belong to.
    pub project: String,
    /// The repositories, `owner/name`; none means every one.
    #[serde(default)]
    pub repos: Vec<String>,
    /// The events, `kind` or `kind.action`.
    #[serde(default)]
    pub events: Vec<String>,
    /// The ticket title template; empty takes the default.
    #[serde(default)]
    pub title: String,
    /// The ticket description template; empty takes the default.
    #[serde(default)]
    pub body: String,
}

impl PutTriggerBody {
    /// The trigger of `workspace` called `name` the body describes, created at `now`.
    ///
    /// # Errors
    /// [`DomainError`] for an invalid name, source, event, repository or template.
    pub fn into_trigger(
        self,
        workspace: WorkspaceName,
        name: &str,
        now: i64,
    ) -> Result<Trigger, DomainError> {
        Trigger::new(
            workspace,
            TriggerName::new(name)?,
            TriggerSource::parse(&self.source)?,
            AgentName::new(&self.agent)?,
            &self.project,
            &self.repos,
            &self.events,
            &self.title,
            &self.body,
            now,
        )
    }
}

/// The answer of `PUT /triggers/{name}`: the trigger, and its webhook secret only when this call
/// created it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppliedTriggerDto {
    /// The trigger.
    pub trigger: TriggerDto,
    /// The secret to give GitHub, shown once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret: Option<String>,
}

// ---- conversations (S9, D145)

/// A conversation with an agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationDto {
    /// Its id.
    pub id: String,
    /// Its workspace.
    pub workspace: String,
    /// The agent that answers.
    pub agent: String,
    /// The project it is about; absent for the whole workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// Its title.
    pub title: String,
    /// The provider session its turns resume; absent until the first turn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider_session: Option<String>,
    /// `open` or `closed`.
    pub status: String,
    /// Whether it closed because its agent was deleted (D152); absent (false) otherwise.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub agent_deleted: bool,
    /// When it was opened.
    pub created_at: i64,
    /// The last change.
    pub updated_at: i64,
    /// The tokens (input plus output) its turns have spent; zero from an older orchestrator.
    #[serde(default)]
    pub spent_tokens: u64,
    /// The tokens it may spend; the default budget from an older orchestrator.
    #[serde(default = "default_talk_budget")]
    pub budget_tokens: u64,
}

fn default_talk_budget() -> u64 {
    DEFAULT_TALK_BUDGET_TOKENS
}

impl From<&Conversation> for ConversationDto {
    fn from(c: &Conversation) -> Self {
        Self {
            id: c.id.to_string(),
            workspace: c.workspace.to_string(),
            agent: c.agent.to_string(),
            project: c.project.clone(),
            title: c.title.clone(),
            provider_session: c.provider_session.clone(),
            status: c.status.as_str().to_owned(),
            agent_deleted: c.agent_deleted,
            created_at: c.created_at,
            updated_at: c.updated_at,
            spent_tokens: c.spent_tokens,
            budget_tokens: c.budget_tokens,
        }
    }
}

impl TryFrom<ConversationDto> for Conversation {
    type Error = DomainError;

    fn try_from(dto: ConversationDto) -> Result<Self, DomainError> {
        Ok(Self {
            id: ConversationId::new(dto.id),
            workspace: WorkspaceName::new(&dto.workspace)?,
            agent: AgentName::new(&dto.agent)?,
            project: dto.project,
            title: dto.title,
            provider_session: dto.provider_session,
            status: ConversationStatus::parse(&dto.status)?,
            agent_deleted: dto.agent_deleted,
            created_at: dto.created_at,
            updated_at: dto.updated_at,
            spent_tokens: dto.spent_tokens,
            budget_tokens: dto.budget_tokens,
        })
    }
}

/// A message of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessageDto {
    /// Its conversation's id.
    pub conversation: String,
    /// Its place in the thread, from 1.
    pub seq: u32,
    /// `human` or `agent`.
    pub author: String,
    /// The text.
    pub text: String,
    /// When.
    pub at: i64,
}

impl From<&ConversationMessage> for ConversationMessageDto {
    fn from(m: &ConversationMessage) -> Self {
        Self {
            conversation: m.conversation.to_string(),
            seq: m.seq,
            author: m.author.as_str().to_owned(),
            text: m.text.clone(),
            at: m.at,
        }
    }
}

impl TryFrom<ConversationMessageDto> for ConversationMessage {
    type Error = DomainError;

    fn try_from(dto: ConversationMessageDto) -> Result<Self, DomainError> {
        Ok(Self {
            conversation: ConversationId::new(dto.conversation),
            seq: dto.seq,
            author: Author::parse(&dto.author)?,
            text: dto.text,
            at: dto.at,
        })
    }
}

/// The body of `POST /v1/conversations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenConversationBody {
    /// The agent that answers.
    pub agent: String,
    /// The project it is about; absent for the whole workspace.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The title; absent takes the default one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

/// The body of `POST /v1/conversations/{conversation}/messages`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostConversationMessageBody {
    /// The text.
    pub text: String,
}

// ---- ticket proposals (S9, T5.4)

/// What a proposed ticket says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedTicketDto {
    /// One line.
    pub title: String,
    /// What to do and why.
    #[serde(default)]
    pub description: String,
    /// How a person will know it is done.
    pub acceptance_criteria: Vec<String>,
}

impl From<&ProposedTicket> for ProposedTicketDto {
    fn from(t: &ProposedTicket) -> Self {
        Self {
            title: t.title.clone(),
            description: t.description.clone(),
            acceptance_criteria: t.acceptance_criteria.clone(),
        }
    }
}

/// A child of a proposal: a ticket for one project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedChildDto {
    /// The project.
    pub project: String,
    /// One line.
    pub title: String,
    /// What to do and why.
    #[serde(default)]
    pub description: String,
    /// How a person will know it is done.
    pub acceptance_criteria: Vec<String>,
}

/// The ticket a confirmed proposal made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalTicketDto {
    /// Its project.
    pub project: String,
    /// Its key.
    pub key: String,
}

/// A proposal of a conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposalDto {
    /// Its id.
    pub id: String,
    /// Its conversation.
    pub conversation: String,
    /// `pending`, `confirmed` or `rejected`.
    pub status: String,
    /// The ticket (the parent, for a conversation of the whole workspace).
    pub ticket: ProposedTicketDto,
    /// The tickets for other projects.
    pub children: Vec<ProposedChildDto>,
    /// The tickets a confirmation made, in order; empty until then.
    pub tickets: Vec<ProposalTicketDto>,
    /// The key of the workspace ticket a confirmation of a whole-workspace proposal made as the
    /// parent of `tickets` (S5); absent otherwise.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    /// When it was proposed.
    pub created_at: i64,
    /// When a person decided it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<i64>,
}

impl From<&ProposalView> for ProposalDto {
    fn from(view: &ProposalView) -> Self {
        let p = &view.proposal;
        Self {
            id: p.id.to_string(),
            conversation: p.conversation.to_string(),
            status: p.status.as_str().to_owned(),
            ticket: ProposedTicketDto::from(&p.ticket),
            children: p
                .children
                .iter()
                .map(|c| ProposedChildDto {
                    project: c.project.clone(),
                    title: c.ticket.title.clone(),
                    description: c.ticket.description.clone(),
                    acceptance_criteria: c.ticket.acceptance_criteria.clone(),
                })
                .collect(),
            tickets: view
                .tickets
                .iter()
                .map(|t| ProposalTicketDto {
                    project: t.project.clone(),
                    key: t.key.to_string(),
                })
                .collect(),
            parent: view.parent.as_ref().map(ToString::to_string),
            created_at: p.created_at,
            decided_at: p.decided_at,
        }
    }
}
