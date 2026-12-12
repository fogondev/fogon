//! `fogon apply -f` and `fogon export` (D139): the workspace, its agents and its projects as a
//! declarative, versionable file. The model of the file, the plan (what applying it would do to
//! the orchestrator) and its execution live here; reading and writing the YAML is an adapter's.
//! Nothing here does I/O: the orchestrator is a port ([`DeclarativeTarget`]).
//!
//! What the file owns, and what it leaves alone:
//!
//! - an agent it lists is owned whole: instructions, profile (provider, model, effort, limits,
//!   runtime, label, `retry_lost`), skills, `max_parallel_runs`, `talk`, `guardrails` and the
//!   `sandbox.image` (left out, the machine's image is used). The `template` is
//!   informational: it names the template a *new* agent starts from and never changes an agent
//!   that exists.
//! - a project it lists owns its `key_prefix` and `repos`. `max_concurrent_runs`, `default_agent`
//!   and `agents` (the assigned ones) are owned when present and kept as the orchestrator has them
//!   when absent.
//! - the project's `system_prompt` (rendered by `fogon sync`, D133) is never in the file: apply
//!   keeps what the orchestrator has, so apply and sync never fight over it.
//! - nothing the file does not list is touched: no agent or project is ever deleted, and an
//!   agent can only be taken off a project the file lists with an `agents` set that leaves it
//!   out.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::hash::Hasher;

use async_trait::async_trait;

use super::config_apply::{FieldChange, safe};
use crate::work::application::{AgentOverrides, WorkError};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, CanCreate, DEFAULT_MAX_CONCURRENT_RUNS, Guardrails, KeyPrefix,
    McpServer, McpTransport, Project, Repo, SecretName, TalkConfig, Trigger, WorkspaceName,
};

/// The version of the file format: `schema: 1`.
pub const DECLARED_SCHEMA: u32 = 1;

/// An agent as the file declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredAgent {
    /// Its name.
    pub name: AgentName,
    /// The template a new agent starts from; informational for one that exists.
    pub template: Option<String>,
    /// What it is told to be and to do.
    pub instructions: String,
    /// How its runs are made. Its `system_prompt` is always none here: it is not in the file.
    pub profile: AgentProfile,
    /// The skills it loads, in the order the file gives.
    pub skills: Vec<String>,
    /// How many of its runs may be active at once.
    pub max_parallel_runs: Option<u32>,
    /// How it talks.
    pub talk: TalkConfig,
    /// What the platform enforces around its runs; the file is the whole agent, so none here
    /// clears them.
    pub guardrails: Guardrails,
    /// The image its sandboxes start from; none: the machine's own (the file is the whole agent,
    /// so none here clears it).
    pub sandbox_image: Option<String>,
    /// The MCP servers it declares besides `fogon`, which is always there and never part of the
    /// file (the file is the whole agent, so none here clears them).
    pub mcp_servers: Vec<McpServer>,
    /// `lean` or `guided` (T2.4d): how much structure the prompt `fogon sync` renders carries;
    /// none: the legacy profile's, else `lean` (the file is the whole agent, so none clears it).
    pub harness: Option<String>,
    /// Where it may create tickets from a run (T7.2); none: the default of its level (the file
    /// is the whole agent, so none clears it).
    pub can_create: Option<CanCreate>,
}

/// A project as the file declares it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclaredProject {
    /// Its name.
    pub name: String,
    /// The prefix of its ticket keys.
    pub key_prefix: KeyPrefix,
    /// Its repositories.
    pub repos: Vec<Repo>,
    /// Active runs it may have at once; the orchestrator's value is kept when none.
    pub max_concurrent_runs: Option<u32>,
    /// The agent that takes its tickets; kept as it is when none (a new project needs one).
    pub default_agent: Option<AgentName>,
    /// The agents assigned to it (the default one always is); the assignments are left alone
    /// when none.
    pub agents: Option<Vec<AgentName>>,
    /// What the platform enforces around every run of the project; the orchestrator's are kept
    /// when none (an empty set clears them).
    pub guardrails: Option<Guardrails>,
}

/// The whole file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Declared {
    /// The workspace it describes.
    pub workspace: WorkspaceName,
    /// Its agents.
    pub agents: Vec<DeclaredAgent>,
    /// Its projects.
    pub projects: Vec<DeclaredProject>,
    /// Its triggers (S13): never a secret, which the orchestrator creates and shows once.
    pub triggers: Vec<Trigger>,
}

impl Declared {
    /// The canonical order: agents and projects by name, repositories by URL, assigned agents by
    /// name and without repeats. Exporting twice gives the same text because of it.
    #[must_use]
    pub fn canonical(mut self) -> Self {
        self.agents.sort_by(|a, b| a.name.cmp(&b.name));
        self.projects.sort_by(|a, b| a.name.cmp(&b.name));
        self.triggers.sort_by(|a, b| a.name.cmp(&b.name));
        for project in &mut self.projects {
            project.repos.sort_by(|a, b| a.url.cmp(&b.url));
            if let Some(agents) = &mut project.agents {
                agents.sort();
                agents.dedup();
            }
        }
        self
    }

    /// Checks what a type cannot: no name or repository listed twice.
    ///
    /// # Errors
    /// A one-line message naming the repeat.
    pub fn check(&self) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        for agent in &self.agents {
            if !seen.insert(agent.name.as_str()) {
                return Err(format!("agent {} is listed twice", agent.name));
            }
        }
        let mut seen = BTreeSet::new();
        for trigger in &self.triggers {
            if !seen.insert(trigger.name.as_str()) {
                return Err(format!("trigger {} is listed twice", trigger.name));
            }
        }
        let mut seen = BTreeSet::new();
        for project in &self.projects {
            if !seen.insert(project.name.as_str()) {
                return Err(format!("project {} is listed twice", safe(&project.name)));
            }
            let mut urls = BTreeSet::new();
            for repo in &project.repos {
                if !urls.insert(repo.url.as_str()) {
                    return Err(format!(
                        "project {} lists the repository {} twice",
                        safe(&project.name),
                        safe(&repo.url)
                    ));
                }
            }
        }
        Ok(())
    }
}

/// The orchestrator, as apply and export see it: one workspace. The control plane (with a
/// workspace) and the remote client both implement it.
#[async_trait]
pub trait DeclarativeTarget: Send + Sync {
    /// The agents of the workspace.
    ///
    /// # Errors
    /// [`WorkError`] when the orchestrator cannot be read.
    async fn agents(&self) -> Result<Vec<Agent>, WorkError>;

    /// The projects of the workspace.
    ///
    /// # Errors
    /// [`WorkError`] when the orchestrator cannot be read.
    async fn projects(&self) -> Result<Vec<Project>, WorkError>;

    /// The agents assigned to a project.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project.
    async fn assigned(&self, project: &str) -> Result<Vec<AgentName>, WorkError>;

    /// Whether the project has tickets: its key prefix is then fixed.
    ///
    /// # Errors
    /// [`WorkError`] when the orchestrator cannot be read.
    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError>;

    /// Creates an agent from a template; `overrides` replace what it gives.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown template; [`WorkError::Conflict`] for a name taken.
    async fn create_agent(
        &self,
        name: &AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError>;

    /// Replaces an agent that exists (its template is never changed).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such agent.
    async fn edit_agent(&self, agent: &Agent) -> Result<(), WorkError>;

    /// Creates or updates a project.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when its key prefix is taken or cannot change.
    async fn apply_project(&self, project: Project) -> Result<(), WorkError>;

    /// Assigns an agent to a project; twice changes nothing.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or agent.
    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError>;

    /// Takes an agent off a project.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] for the project's default agent.
    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError>;

    /// Makes an agent the default of a project, assigning it when it was not.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or agent.
    async fn set_default_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError>;

    /// Whether this orchestrator keeps triggers (S13): a file with triggers is blocked on one that
    /// does not.
    fn keeps_triggers(&self) -> bool {
        false
    }

    /// The triggers of the workspace; none for a target that keeps none.
    ///
    /// # Errors
    /// [`WorkError`] when the orchestrator cannot be read.
    async fn triggers(&self) -> Result<Vec<Trigger>, WorkError> {
        Ok(Vec::new())
    }

    /// Creates a trigger or replaces the configuration of one that exists. A new one gets a
    /// webhook secret the orchestrator keeps: it is not returned here, `fogon trigger
    /// rotate-secret` gives one to put in GitHub.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown agent or project; [`WorkError::Conflict`] when the
    /// agent is not assigned to the project.
    async fn put_trigger(&self, _trigger: &Trigger) -> Result<(), WorkError> {
        Err(WorkError::Unavailable(
            "this orchestrator keeps no triggers".to_owned(),
        ))
    }
}

/// A reference to a target is a target: the code that plans and applies borrows it.
#[async_trait]
impl<T: DeclarativeTarget + ?Sized> DeclarativeTarget for &T {
    async fn agents(&self) -> Result<Vec<Agent>, WorkError> {
        (**self).agents().await
    }

    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        (**self).projects().await
    }

    async fn assigned(&self, project: &str) -> Result<Vec<AgentName>, WorkError> {
        (**self).assigned(project).await
    }

    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError> {
        (**self).has_tickets(project).await
    }

    async fn create_agent(
        &self,
        name: &AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError> {
        (**self).create_agent(name, template, overrides).await
    }

    async fn edit_agent(&self, agent: &Agent) -> Result<(), WorkError> {
        (**self).edit_agent(agent).await
    }

    async fn apply_project(&self, project: Project) -> Result<(), WorkError> {
        (**self).apply_project(project).await
    }

    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        (**self).assign_agent(project, agent).await
    }

    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        (**self).unassign_agent(project, agent).await
    }

    async fn set_default_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        (**self).set_default_agent(project, agent).await
    }

    fn keeps_triggers(&self) -> bool {
        (**self).keeps_triggers()
    }

    async fn triggers(&self) -> Result<Vec<Trigger>, WorkError> {
        (**self).triggers().await
    }

    async fn put_trigger(&self, trigger: &Trigger) -> Result<(), WorkError> {
        (**self).put_trigger(trigger).await
    }
}

/// Why an apply or export failed. Messages are one line and never hold a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DeclError {
    /// The file is not usable as it is.
    #[error("{0}")]
    Invalid(String),
    /// The orchestrator failed.
    #[error("the orchestrator failed: {0}")]
    Target(WorkError),
    /// The plan has blockers.
    #[error("the plan is blocked: {}", .0.join("; "))]
    Blocked(Vec<String>),
}

impl From<WorkError> for DeclError {
    fn from(error: WorkError) -> Self {
        Self::Target(error)
    }
}

/// What the plan does to one kind of thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclAction {
    /// Creates it.
    Create,
    /// Changes what is there.
    Update,
    /// Assigns an agent to a project.
    Assign,
    /// Makes an agent the default of a project.
    SetDefault,
    /// Takes an agent off a project.
    Unassign,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Op {
    CreateAgent(Box<Agent>),
    EditAgent(Box<Agent>),
    ApplyProject(Box<Project>),
    Assign { project: String, agent: AgentName },
    SetDefault { project: String, agent: AgentName },
    Unassign { project: String, agent: AgentName },
    PutTrigger(Box<Trigger>),
}

/// One thing the plan would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclChange {
    /// What it does.
    pub action: DeclAction,
    /// The group it is shown under: `agent`, `project`, `assignment` or `trigger`.
    pub kind: &'static str,
    /// What it is about.
    pub subject: String,
    /// The fields that differ, for an update; a short reason otherwise.
    pub fields: Vec<FieldChange>,
    op: Op,
}

/// The result of comparing the file with the orchestrator.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclPlan {
    /// Where it applies.
    pub destination: String,
    /// The changes, in the order apply runs them: agents, projects, assignments, defaults, and
    /// last the assignments taken off (an old default cannot go before the new one is set).
    pub changes: Vec<DeclChange>,
    /// Reasons the plan cannot be applied.
    pub blockers: Vec<String>,
    /// Hash of the plan: 16 lowercase hex digits.
    pub fingerprint: String,
}

/// What an apply did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeclReport {
    /// What was done, one line each, in order.
    pub applied: Vec<String>,
    /// The same, as (action, kind, subject), in order.
    pub done: Vec<(DeclAction, &'static str, String)>,
    /// Why it stopped, when it did not do everything.
    pub failure: Option<DeclError>,
}

fn show<T: std::fmt::Display>(value: Option<T>) -> String {
    value.map_or_else(|| "(unset)".to_owned(), |value| value.to_string())
}

/// The MCP servers of an agent in one line for a plan: names, where they go, secret names (never
/// values) and tools.
fn describe_servers(servers: &[McpServer]) -> String {
    if servers.is_empty() {
        return "(none)".to_owned();
    }
    servers
        .iter()
        .map(|server| {
            let target = match &server.transport {
                McpTransport::Stdio { command, .. } => format!("stdio {command}"),
                McpTransport::Http { url } => format!("http {url}"),
            };
            let secrets: Vec<&str> = server.secrets.iter().map(SecretName::as_str).collect();
            format!(
                "{}[{target}; secrets: {}; tools: {}]",
                server.name,
                secrets.join(","),
                server.tools.join(",")
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// The owned fields of an agent that differ, as `old → new`.
#[allow(clippy::too_many_lines)] // one `push` per field of the agent
fn agent_differences(live: &Agent, desired: &Agent) -> Vec<FieldChange> {
    let mut fields = Vec::new();
    let mut push = |name: &str, old: String, new: String| {
        if old != new {
            fields.push(FieldChange {
                name: name.to_owned(),
                detail: format!("{} → {}", safe(&old), safe(&new)),
            });
        }
    };
    let (a, b) = (&live.profile, &desired.profile);
    push("provider", a.provider.clone(), b.provider.clone());
    push("model", show(a.model.as_deref()), show(b.model.as_deref()));
    push(
        "effort",
        show(a.effort.as_deref()),
        show(b.effort.as_deref()),
    );
    push(
        "runtime",
        show(a.runtime.as_deref()),
        show(b.runtime.as_deref()),
    );
    push("label", show(a.label.as_deref()), show(b.label.as_deref()));
    push(
        "retry_lost",
        a.retry_lost.to_string(),
        b.retry_lost.to_string(),
    );
    push(
        "limits.minutes",
        show(a.limits_minutes),
        show(b.limits_minutes),
    );
    push(
        "limits.tokens",
        show(a.limits_tokens),
        show(b.limits_tokens),
    );
    push(
        "skills",
        format!("{:?}", live.skills),
        format!("{:?}", desired.skills),
    );
    push(
        "max_parallel_runs",
        show(live.max_parallel_runs),
        show(desired.max_parallel_runs),
    );
    push(
        "talk",
        live.talk.enabled.to_string(),
        desired.talk.enabled.to_string(),
    );
    push(
        "sandbox.image",
        show(live.sandbox_image.as_deref()),
        show(desired.sandbox_image.as_deref()),
    );
    push(
        "mcp_servers",
        describe_servers(&live.mcp_servers),
        describe_servers(&desired.mcp_servers),
    );
    push(
        "harness",
        show(live.harness.as_deref()),
        show(desired.harness.as_deref()),
    );
    push(
        "can_create",
        show(live.can_create.map(CanCreate::as_str)),
        show(desired.can_create.map(CanCreate::as_str)),
    );
    if live.instructions != desired.instructions {
        fields.push(FieldChange {
            name: "instructions".to_owned(),
            detail: "the instructions change".to_owned(),
        });
    }
    if live.guardrails != desired.guardrails {
        fields.push(guardrails_change(&live.guardrails, &desired.guardrails));
    }
    fields
}

/// A short account of what is set in guardrails: counts of lists and the ceilings.
fn guardrails_summary(g: &Guardrails) -> String {
    let mut parts = Vec::new();
    let mut list = |name: &str, len: usize| {
        if len > 0 {
            parts.push(format!("{name} {len}"));
        }
    };
    list("commands.allow", g.commands.allow.len());
    list("commands.deny", g.commands.deny.len());
    list("network.allow", g.network.allow.len());
    list("pr.protected_paths", g.pr.protected_paths.len());
    list("before_start", g.before_start.len());
    list("before_done", g.before_done.len());
    if let Some(minutes) = g.limits.minutes {
        parts.push(format!("limits.minutes {minutes}"));
    }
    if let Some(tokens) = g.limits.tokens {
        parts.push(format!("limits.tokens {tokens}"));
    }
    if let Some(lines) = g.pr.max_lines {
        parts.push(format!("pr.max_lines {lines}"));
    }
    if parts.is_empty() {
        "(none)".to_owned()
    } else {
        parts.join(", ")
    }
}

fn guardrails_change(old: &Guardrails, new: &Guardrails) -> FieldChange {
    FieldChange {
        name: "guardrails".to_owned(),
        detail: format!(
            "{} → {}",
            safe(&guardrails_summary(old)),
            safe(&guardrails_summary(new))
        ),
    }
}

/// The owned fields of a project that differ.
fn project_differences(live: &Project, desired: &Project) -> Vec<FieldChange> {
    let mut fields = Vec::new();
    let mut push = |name: &str, old: String, new: String| {
        if old != new {
            fields.push(FieldChange {
                name: name.to_owned(),
                detail: format!("{} → {}", safe(&old), safe(&new)),
            });
        }
    };
    push(
        "key_prefix",
        live.key_prefix.as_str().to_owned(),
        desired.key_prefix.as_str().to_owned(),
    );
    let repos = |project: &Project| {
        let mut list: Vec<String> = project
            .repos
            .iter()
            .map(|repo| format!("{}{}", if repo.home { "*" } else { "" }, repo.url))
            .collect();
        list.sort();
        list.join(", ")
    };
    push("repos", repos(live), repos(desired));
    push(
        "max_concurrent_runs",
        live.max_concurrent_runs.to_string(),
        desired.max_concurrent_runs.to_string(),
    );
    if live.guardrails != desired.guardrails {
        fields.push(guardrails_change(&live.guardrails, &desired.guardrails));
    }
    fields
}

/// The fields of a project's own profile that sync owns and that differ.
fn profile_differences(live: &Project, desired: &Project) -> Vec<FieldChange> {
    let mut fields = Vec::new();
    let mut push = |name: &str, old: String, new: String| {
        if old != new {
            fields.push(FieldChange {
                name: name.to_owned(),
                detail: format!("{} → {}", safe(&old), safe(&new)),
            });
        }
    };
    let (a, b) = (&live.profile, &desired.profile);
    push("provider", a.provider.clone(), b.provider.clone());
    push("model", show(a.model.as_deref()), show(b.model.as_deref()));
    push(
        "effort",
        show(a.effort.as_deref()),
        show(b.effort.as_deref()),
    );
    push(
        "limits.minutes",
        show(a.limits_minutes),
        show(b.limits_minutes),
    );
    push(
        "limits.tokens",
        show(a.limits_tokens),
        show(b.limits_tokens),
    );
    if a.system_prompt != b.system_prompt {
        fields.push(FieldChange {
            name: "prompt".to_owned(),
            detail: "the agent's instructions change".to_owned(),
        });
    }
    fields
}

/// The agent as the file wants it: what exists, with the owned fields of the file. The
/// profile's system prompt stays what the orchestrator has.
fn desired_agent(declared: &DeclaredAgent, live: &Agent) -> Agent {
    let mut agent = live.clone();
    agent.instructions.clone_from(&declared.instructions);
    let prompt = live.profile.system_prompt.clone();
    agent.profile = declared.profile.clone();
    agent.profile.system_prompt = prompt;
    agent.skills.clone_from(&declared.skills);
    agent.max_parallel_runs = declared.max_parallel_runs;
    agent.talk = declared.talk.clone();
    agent.guardrails = declared.guardrails.clone();
    agent.sandbox_image.clone_from(&declared.sandbox_image);
    agent.mcp_servers.clone_from(&declared.mcp_servers);
    agent.harness.clone_from(&declared.harness);
    agent.can_create = declared.can_create;
    agent
}

fn new_agent(declared: &DeclaredAgent, workspace: &WorkspaceName) -> Agent {
    let mut agent = Agent::new(
        workspace.clone(),
        declared.name.clone(),
        declared.profile.clone(),
        0,
    );
    agent.instructions.clone_from(&declared.instructions);
    agent.skills.clone_from(&declared.skills);
    agent.max_parallel_runs = declared.max_parallel_runs;
    agent.talk = declared.talk.clone();
    agent.guardrails = declared.guardrails.clone();
    agent.sandbox_image.clone_from(&declared.sandbox_image);
    agent.mcp_servers.clone_from(&declared.mcp_servers);
    agent.harness.clone_from(&declared.harness);
    agent.can_create = declared.can_create;
    agent.template.clone_from(&declared.template);
    agent
}

fn change(
    action: DeclAction,
    kind: &'static str,
    subject: String,
    fields: Vec<FieldChange>,
    op: Op,
) -> DeclChange {
    DeclChange {
        action,
        kind,
        subject,
        fields,
        op,
    }
}

fn note(name: &str, detail: String) -> Vec<FieldChange> {
    vec![FieldChange {
        name: name.to_owned(),
        detail,
    }]
}

/// What `fogon sync` owns of a project besides what the file says (D133, D139): the rendered
/// system prompt of each project. A project listed here gets that prompt, and its profile
/// (provider, model, effort, limits) and prompt are compared with the stored ones, so the plan
/// shows what sync changes of them. Without an overlay the prompt is the orchestrator's.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncOverlay {
    /// The prompt of each project, by project name.
    pub prompts: BTreeMap<String, String>,
}

/// Computes the plan: what applying `declared` would do to the orchestrator.
///
/// # Errors
/// [`DeclError::Invalid`] for a file that repeats a name; [`DeclError::Target`] when the
/// orchestrator cannot be read.
pub async fn plan_declared(
    declared: &Declared,
    target: &dyn DeclarativeTarget,
    destination: &str,
) -> Result<DeclPlan, DeclError> {
    plan_declared_with(declared, target, destination, &SyncOverlay::default()).await
}

/// [`plan_declared`] with what sync adds to its projects.
///
/// # Errors
/// As [`plan_declared`].
#[allow(clippy::too_many_lines)] // one pass per kind of thing, in the order apply runs them
pub async fn plan_declared_with(
    declared: &Declared,
    target: &dyn DeclarativeTarget,
    destination: &str,
    overlay: &SyncOverlay,
) -> Result<DeclPlan, DeclError> {
    let declared = declared.clone().canonical();
    declared.check().map_err(DeclError::Invalid)?;
    let live_agents = target.agents().await?;
    let live_projects = target.projects().await?;
    let mut blockers = Vec::new();
    let mut agent_changes = Vec::new();
    // The profile each agent will have once the agents are applied: a project apply copies the
    // profile onto its default agent, so it must carry the agent's own.
    let mut profiles: BTreeMap<AgentName, AgentProfile> = live_agents
        .iter()
        .map(|agent| (agent.name.clone(), agent.profile.clone()))
        .collect();
    for wanted in &declared.agents {
        match live_agents.iter().find(|agent| agent.name == wanted.name) {
            None => {
                let agent = new_agent(wanted, &declared.workspace);
                profiles.insert(agent.name.clone(), agent.profile.clone());
                let template = agent
                    .template
                    .clone()
                    .unwrap_or_else(|| "generic".to_owned());
                agent_changes.push(change(
                    DeclAction::Create,
                    "agent",
                    wanted.name.to_string(),
                    note("template", template),
                    Op::CreateAgent(Box::new(agent)),
                ));
            }
            Some(live) => {
                let agent = desired_agent(wanted, live);
                profiles.insert(agent.name.clone(), agent.profile.clone());
                let fields = agent_differences(live, &agent);
                if !fields.is_empty() {
                    agent_changes.push(change(
                        DeclAction::Update,
                        "agent",
                        wanted.name.to_string(),
                        fields,
                        Op::EditAgent(Box::new(agent)),
                    ));
                }
            }
        }
    }

    let mut project_changes = Vec::new();
    let mut assigns = Vec::new();
    let mut defaults = Vec::new();
    let mut unassigns = Vec::new();
    for wanted in &declared.projects {
        let live = live_projects
            .iter()
            .find(|project| project.name == wanted.name);
        let name = safe(&wanted.name);
        let before = blockers.len();
        if let Some(owner) = live_projects
            .iter()
            .find(|other| other.key_prefix == wanted.key_prefix && other.name != wanted.name)
        {
            blockers.push(format!(
                "key prefix {} of project {name} is used by project {} in this workspace",
                wanted.key_prefix.as_str(),
                safe(&owner.name)
            ));
        }
        if let Some(live) = live
            && live.key_prefix != wanted.key_prefix
            && target.has_tickets(&wanted.name).await?
        {
            blockers.push(format!(
                "project {name} has tickets, so its key prefix cannot change from {} to {}: set key_prefix back to {} in the file",
                live.key_prefix.as_str(),
                wanted.key_prefix.as_str(),
                live.key_prefix.as_str()
            ));
        }
        if live.is_none() && wanted.default_agent.is_none() {
            blockers.push(format!(
                "project {name} is new: set its default_agent, the agent that takes its tickets"
            ));
        }
        for named in wanted
            .default_agent
            .iter()
            .chain(wanted.agents.iter().flatten())
        {
            if !profiles.contains_key(named) {
                blockers.push(format!(
                    "project {name} names the agent {named}, which is neither in the file nor in the workspace"
                ));
            }
        }
        if blockers.len() > before {
            continue;
        }
        let live_default = live.and_then(|project| project.default_agent.clone());
        let effective_default = wanted.default_agent.clone().or(live_default.clone());

        let mut desired = live.cloned().unwrap_or_else(|| {
            let profile = wanted
                .default_agent
                .as_ref()
                .and_then(|agent| profiles.get(agent))
                .cloned()
                .unwrap_or_else(|| AgentProfile::new("claude-code"));
            Project::new(&wanted.name, wanted.key_prefix.clone(), profile)
        });
        desired.workspace = declared.workspace.clone();
        if let Some(guardrails) = &wanted.guardrails {
            desired.guardrails = guardrails.clone();
        }
        desired.key_prefix = wanted.key_prefix.clone();
        desired.repos.clone_from(&wanted.repos);
        desired.max_concurrent_runs = wanted
            .max_concurrent_runs
            .or(live.map(|project| project.max_concurrent_runs))
            .unwrap_or(DEFAULT_MAX_CONCURRENT_RUNS);
        // Applying a project copies its profile onto its default agent *at that moment* (a new
        // default is set later): give it that agent's own, so an agent edited in the app is not
        // undone by a project that did not change.
        let prompt = live.and_then(|project| project.profile.system_prompt.clone());
        let at_apply = if live.is_some() {
            &live_default
        } else {
            &wanted.default_agent
        };
        if let Some(profile) = at_apply.as_ref().and_then(|d| profiles.get(d)) {
            desired.profile = profile.clone();
        }
        // A new project has no rendered prompt yet: its default agent keeps its own, so a project
        // that shares the agent never wipes the prompt sync rendered for it (D133).
        desired.profile.system_prompt = prompt.or_else(|| desired.profile.system_prompt.take());
        let synced = overlay.prompts.get(&wanted.name);
        if let Some(rendered) = synced {
            desired.profile.system_prompt = Some(rendered.clone());
        }
        match live {
            None => {
                desired.default_agent.clone_from(&wanted.default_agent);
                project_changes.push(change(
                    DeclAction::Create,
                    "project",
                    wanted.name.clone(),
                    note("key", wanted.key_prefix.as_str().to_owned()),
                    Op::ApplyProject(Box::new(desired)),
                ));
            }
            Some(live) => {
                let mut fields = project_differences(live, &desired);
                if synced.is_some() {
                    fields.extend(profile_differences(live, &desired));
                }
                if !fields.is_empty() {
                    project_changes.push(change(
                        DeclAction::Update,
                        "project",
                        wanted.name.clone(),
                        fields,
                        Op::ApplyProject(Box::new(desired)),
                    ));
                }
            }
        }
        if let Some(listed) = &wanted.agents {
            let assigned: BTreeSet<AgentName> = if live.is_some() {
                target.assigned(&wanted.name).await?.into_iter().collect()
            } else {
                BTreeSet::new()
            };
            let mut want: BTreeSet<AgentName> = listed.iter().cloned().collect();
            want.extend(effective_default.clone());
            for agent in want.difference(&assigned) {
                // A new project, or a new default, gets its default assigned by setting it.
                if Some(agent) == wanted.default_agent.as_ref() {
                    continue;
                }
                assigns.push(change(
                    DeclAction::Assign,
                    "assignment",
                    format!("{agent} → {name}"),
                    Vec::new(),
                    Op::Assign {
                        project: wanted.name.clone(),
                        agent: agent.clone(),
                    },
                ));
            }
            for agent in assigned.difference(&want) {
                unassigns.push(change(
                    DeclAction::Unassign,
                    "assignment",
                    format!("{agent} from {name}"),
                    Vec::new(),
                    Op::Unassign {
                        project: wanted.name.clone(),
                        agent: agent.clone(),
                    },
                ));
            }
        }
        if let (Some(live), Some(agent)) = (live, &wanted.default_agent)
            && live.default_agent.as_ref() != Some(agent)
        {
            defaults.push(change(
                DeclAction::SetDefault,
                "assignment",
                format!(
                    "{name} default: {} → {agent}",
                    show(live.default_agent.as_ref())
                ),
                Vec::new(),
                Op::SetDefault {
                    project: wanted.name.clone(),
                    agent: agent.clone(),
                },
            ));
        }
    }
    let mut trigger_changes = Vec::new();
    if !declared.triggers.is_empty() {
        if target.keeps_triggers() {
            let live_triggers = target.triggers().await?;
            for wanted in &declared.triggers {
                let name = wanted.name.to_string();
                if !profiles.contains_key(&wanted.agent) {
                    blockers.push(format!(
                        "trigger {name} names the agent {}, which is neither in the file nor in the workspace",
                        wanted.agent
                    ));
                }
                let known_project = declared.projects.iter().any(|p| p.name == wanted.project)
                    || live_projects.iter().any(|p| p.name == wanted.project);
                if !known_project {
                    blockers.push(format!(
                        "trigger {name} names the project {}, which is neither in the file nor in the workspace",
                        safe(&wanted.project)
                    ));
                }
                match live_triggers.iter().find(|live| live.name == wanted.name) {
                    None => trigger_changes.push(change(
                        DeclAction::Create,
                        "trigger",
                        name,
                        note("events", wanted.events.join(",")),
                        Op::PutTrigger(Box::new(wanted.clone())),
                    )),
                    Some(live) => {
                        let fields = trigger_differences(live, wanted);
                        if !fields.is_empty() {
                            trigger_changes.push(change(
                                DeclAction::Update,
                                "trigger",
                                name,
                                fields,
                                Op::PutTrigger(Box::new(wanted.clone())),
                            ));
                        }
                    }
                }
            }
        } else {
            blockers.push("this orchestrator keeps no triggers".to_owned());
        }
    }
    let mut changes = agent_changes;
    changes.extend(project_changes);
    changes.extend(assigns);
    changes.extend(defaults);
    changes.extend(trigger_changes);
    changes.extend(unassigns);
    let fingerprint = fingerprint(destination, &changes);
    Ok(DeclPlan {
        destination: destination.to_owned(),
        changes,
        blockers,
        fingerprint,
    })
}

/// The fields of a trigger that differ, as `old → new`.
fn trigger_differences(live: &Trigger, desired: &Trigger) -> Vec<FieldChange> {
    let mut fields = Vec::new();
    let mut push = |name: &str, old: String, new: String| {
        if old != new {
            fields.push(FieldChange {
                name: name.to_owned(),
                detail: format!("{} → {}", safe(&old), safe(&new)),
            });
        }
    };
    push(
        "source",
        live.source.as_str().to_owned(),
        desired.source.as_str().to_owned(),
    );
    push("agent", live.agent.to_string(), desired.agent.to_string());
    push("project", live.project.clone(), desired.project.clone());
    push("repos", live.repos.join(","), desired.repos.join(","));
    push("events", live.events.join(","), desired.events.join(","));
    push("title", live.title.clone(), desired.title.clone());
    push("body", live.body.clone(), desired.body.clone());
    fields
}

/// Hash of the plan: where it applies and every operation in order. `DefaultHasher::new()` has
/// fixed keys, so the value is stable for one Fogón build.
fn fingerprint(destination: &str, changes: &[DeclChange]) -> String {
    let mut hasher = std::hash::DefaultHasher::new();
    let mut put = |text: &str| {
        hasher.write(&(text.len() as u64).to_le_bytes());
        hasher.write(text.as_bytes());
    };
    put(destination);
    for change in changes {
        put(&format!("{:?}", change.op));
    }
    format!("{:016x}", hasher.finish())
}

impl DeclPlan {
    /// The plan as text: one line per change with the fields that differ, then blockers, the
    /// counts and the fingerprint.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = format!("Orchestrator: {}\n\n", safe(&self.destination));
        if self.changes.is_empty() && self.blockers.is_empty() {
            out.push_str("No changes. The orchestrator matches the file.\n");
        }
        for (kind, title) in [
            ("agent", "Agents"),
            ("project", "Projects"),
            ("assignment", "Assignments"),
            ("trigger", "Triggers"),
        ] {
            let group: Vec<&DeclChange> = self
                .changes
                .iter()
                .filter(|change| change.kind == kind)
                .collect();
            if group.is_empty() {
                continue;
            }
            let _ = writeln!(out, "{title}");
            for change in group {
                let symbol = match change.action {
                    DeclAction::Create | DeclAction::Assign => '+',
                    DeclAction::Update | DeclAction::SetDefault => '~',
                    DeclAction::Unassign => '-',
                };
                let verb = match change.action {
                    DeclAction::Create => "create ",
                    DeclAction::Update => "update ",
                    DeclAction::Assign => "assign ",
                    DeclAction::SetDefault => "set ",
                    DeclAction::Unassign => "unassign ",
                };
                let _ = writeln!(out, "  {symbol} {verb}{}", change.subject);
                for field in &change.fields {
                    let _ = writeln!(out, "      {}: {}", field.name, field.detail);
                }
            }
            out.push('\n');
        }
        if !self.blockers.is_empty() {
            out.push_str("Blocked:\n");
            for blocker in &self.blockers {
                let _ = writeln!(out, "  ! {blocker}");
            }
            out.push('\n');
        }
        if self.blockers.is_empty() {
            if !self.changes.is_empty() {
                let _ = writeln!(out, "Plan: {} changes.", self.changes.len());
                let _ = writeln!(out, "Plan fingerprint: {}", self.fingerprint);
            }
        } else {
            out.push_str("The plan has blockers: fix them and run 'fogon apply' again.\n");
        }
        out
    }
}

impl DeclReport {
    /// What was done, one line each, then a summary.
    #[must_use]
    pub fn render(&self) -> String {
        let mut out = String::new();
        for line in &self.applied {
            let _ = writeln!(out, "{line}");
        }
        let _ = writeln!(out, "Applied {} changes.", self.applied.len());
        out
    }
}

/// Applies `declared`: the plan is computed and, with no blockers, run in order. The first
/// failure stops it; the report says what was done and why it stopped.
///
/// # Errors
/// [`DeclError`] when the plan cannot be computed or has blockers; nothing was changed.
pub async fn apply_declared(
    declared: &Declared,
    target: &dyn DeclarativeTarget,
    destination: &str,
) -> Result<DeclReport, DeclError> {
    let plan = plan_declared(declared, target, destination).await?;
    if !plan.blockers.is_empty() {
        return Err(DeclError::Blocked(plan.blockers));
    }
    Ok(execute_plan(plan, target).await)
}

/// Runs the changes of a plan that was already computed and has no blockers, in order. The first
/// failure stops it; the report says what was done and why it stopped.
pub async fn execute_plan(plan: DeclPlan, target: &dyn DeclarativeTarget) -> DeclReport {
    let mut report = DeclReport {
        applied: Vec::new(),
        done: Vec::new(),
        failure: None,
    };
    for change in plan.changes {
        let line = format!("{} {}", change.action.verb(), change.subject_line());
        if let Err(error) = run(&change.op, target).await {
            report.failure = Some(DeclError::Target(error));
            break;
        }
        report.applied.push(line);
        report
            .done
            .push((change.action, change.kind, change.subject));
    }
    report
}

impl DeclAction {
    fn verb(self) -> &'static str {
        match self {
            Self::Create => "created",
            Self::Update => "updated",
            Self::Assign => "assigned",
            Self::SetDefault => "set",
            Self::Unassign => "unassigned",
        }
    }
}

impl DeclChange {
    /// The project a project change would put, as the orchestrator will keep it.
    #[must_use]
    pub fn project(&self) -> Option<&Project> {
        match &self.op {
            Op::ApplyProject(project) => Some(project),
            _ => None,
        }
    }

    fn subject_line(&self) -> String {
        match self.kind {
            "assignment" => self.subject.clone(),
            kind => format!("{kind} {}", self.subject),
        }
    }
}

async fn run(op: &Op, target: &dyn DeclarativeTarget) -> Result<(), WorkError> {
    match op {
        Op::CreateAgent(agent) => {
            let overrides = AgentOverrides {
                instructions: Some(agent.instructions.clone()),
                skills: Some(agent.skills.clone()),
                profile: Some(agent.profile.clone()),
                max_parallel_runs: agent.max_parallel_runs,
                talk: Some(agent.talk.clone()),
                guardrails: Some(agent.guardrails.clone()),
                sandbox_image: agent.sandbox_image.clone(),
                mcp_servers: Some(agent.mcp_servers.clone()),
                harness: agent.harness.clone(),
                can_create: agent.can_create,
                ..AgentOverrides::default()
            };
            let made = target
                .create_agent(&agent.name, agent.template.as_deref(), overrides)
                .await?;
            // What a template gives and an override cannot take away (a cap of runs the file
            // leaves unset) is put right, so the agent is the file's from the start.
            let mut wanted = (**agent).clone();
            wanted
                .profile
                .system_prompt
                .clone_from(&made.profile.system_prompt);
            if !agent_differences(&made, &wanted).is_empty() {
                target.edit_agent(&wanted).await?;
            }
            Ok(())
        }
        Op::EditAgent(agent) => target.edit_agent(agent).await,
        Op::ApplyProject(project) => target.apply_project((**project).clone()).await,
        Op::Assign { project, agent } => target.assign_agent(project, agent).await,
        Op::SetDefault { project, agent } => target.set_default_agent(project, agent).await,
        Op::Unassign { project, agent } => target.unassign_agent(project, agent).await,
        Op::PutTrigger(trigger) => target.put_trigger(trigger).await,
    }
}

/// The workspace as a [`Declared`] value: what `fogon export` writes. It is in canonical order,
/// so applying it back plans nothing.
///
/// # Errors
/// [`WorkError`] when the orchestrator cannot be read.
pub async fn export_declared(
    workspace: &WorkspaceName,
    target: &dyn DeclarativeTarget,
) -> Result<Declared, WorkError> {
    let agents = target
        .agents()
        .await?
        .into_iter()
        .map(|agent| {
            let mut profile = agent.profile;
            // The rendered prompt belongs to `fogon sync`, not to the file.
            profile.system_prompt = None;
            DeclaredAgent {
                name: agent.name,
                template: agent.template,
                instructions: agent.instructions,
                profile,
                skills: agent.skills,
                max_parallel_runs: agent.max_parallel_runs,
                talk: agent.talk,
                guardrails: agent.guardrails,
                sandbox_image: agent.sandbox_image,
                mcp_servers: agent.mcp_servers,
                harness: agent.harness,
                can_create: agent.can_create,
            }
        })
        .collect();
    let mut projects = Vec::new();
    for project in target.projects().await? {
        let assigned = target.assigned(&project.name).await?;
        projects.push(DeclaredProject {
            name: project.name,
            key_prefix: project.key_prefix,
            repos: project.repos,
            max_concurrent_runs: Some(project.max_concurrent_runs),
            default_agent: project.default_agent,
            agents: Some(assigned),
            guardrails: (!project.guardrails.is_empty()).then_some(project.guardrails),
        });
    }
    // The file carries no creation time: a trigger exports as the file reads it back.
    let triggers = target
        .triggers()
        .await?
        .into_iter()
        .map(|mut trigger| {
            trigger.created_at = 0;
            trigger.workspace = workspace.clone();
            trigger
        })
        .collect();
    Ok(Declared {
        workspace: workspace.clone(),
        agents,
        projects,
        triggers,
    }
    .canonical())
}
