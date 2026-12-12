use std::sync::Arc;

mod agent_tickets;
mod conversations;
mod proposals;
mod turns;
mod workspace_tickets;
pub use agent_tickets::{AgentTicket, CreateAgentTicket};
pub use conversations::OpenConversation;
pub use proposals::{ProposalView, ProposeChild, ProposeTicket};
pub use workspace_tickets::{CreateWorkspaceTicket, WorkspaceTicketView};

use super::error::WorkError;
use super::ports::{
    AgentTemplates, Changes, Clock, DomainEvent, EventBus, IdSource, NewTicket, NoAgentTemplates,
    NoPullStats, ParentLink, PromptPack, PromptSource, PullStats, QueueWaker, TicketFilter,
    TriggerDelivery, WorkStore,
};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, AgentTemplate, Author, CanCreate, CancelEffect, ClaimRequest,
    DEFAULT_TEMPLATE, DomainError, EventKind, Expiry, Failure, Guardrails, LEASE_TTL_MS, Lease,
    MAX_ATTEMPTS, McpServer, Message, MessageId, NewMessage, Origin, Outcome, Project, Run,
    RunEvent, RunId, RunStatus, RunUsage, TalkConfig, TalkSettings, Ticket, TicketDraft, TicketId,
    TicketKey, TicketResult, TicketSession, TicketStatus, TriggerName, Workspace, WorkspaceName,
    accept_events, expiry,
};

/// The agent a run queued now belongs to: the one the ticket names, else the project's default
/// (L51, D154). The run keeps it whatever happens to the ticket afterwards.
fn snapshot_of(named: Option<&AgentName>, project: &Project) -> Option<AgentName> {
    named.or(project.default_agent.as_ref()).cloned()
}

/// How many times a use case reads and writes again after a conflicting writer got in between.
/// The title of a chat before anything is said in it; the first message replaces it.
pub(crate) const PLACEHOLDER_TITLE: &str = "New chat";
const CONFLICT_TRIES: u32 = 5;

/// Messages a task carries at most.
const TASK_MESSAGES: u32 = 200;

/// A human message: it creates the ticket when `ticket` is empty and queues a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostMessage {
    /// The project.
    pub project: String,
    /// The ticket to continue; none creates one (its title is the first line).
    pub ticket: Option<TicketKey>,
    /// The text.
    pub text: String,
    /// The client's retry key: the same one never posts twice.
    pub submission_id: Option<String>,
    /// Where it comes from (a new ticket records it).
    pub origin: Origin,
}

/// What posting did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Posted {
    /// The ticket.
    pub ticket: Ticket,
    /// The message (the stored one, when the submission was a retry).
    pub message: Message,
    /// The run queued for it; none when a queued run already covers the message or on a replay.
    pub run: Option<Run>,
    /// Whether this message created the ticket.
    pub created: bool,
    /// Whether the submission id was already posted: nothing changed.
    pub replayed: bool,
}

/// A ticket made on its own (CLI, API).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateTicket {
    /// The project.
    pub project: String,
    /// The title (its first line).
    pub title: String,
    /// The description.
    pub description: String,
    /// Where it comes from.
    pub origin: Origin,
    /// Whether it goes straight to `todo` with a run, or waits in the backlog.
    pub send_to_work: bool,
}

/// The longest summary `deliver_result` takes, in bytes.
const MAX_RESULT_BYTES: usize = 16_000;
/// The most pull requests a ticket links.
const MAX_PULL_REQUESTS: usize = 20;

fn is_pull_request_url(url: &str) -> bool {
    url.len() <= 500
        && (url.starts_with("https://") || url.starts_with("http://"))
        && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// What the agent delivered, by `deliver_result`'s `outcome`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TicketOutcome {
    /// An answer; the ticket is done.
    Done,
    /// A change to look at; the ticket goes to review.
    Review,
    /// A question to the human; the ticket is blocked.
    Blocked,
}

/// How a runtime closes a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// Status, usage, session and failure.
    pub outcome: Outcome,
    /// What `deliver_result` said; none means review.
    pub delivered: Option<TicketOutcome>,
    /// The result for the ticket.
    pub result: Option<TicketResult>,
}

impl Completion {
    fn with(status: RunStatus, failure: Option<Failure>) -> Self {
        Self {
            outcome: Outcome {
                status,
                usage: RunUsage::default(),
                session: None,
                failure,
            },
            delivered: None,
            result: None,
        }
    }

    /// The run succeeded and delivered nothing: the ticket goes to review.
    #[must_use]
    pub fn succeeded() -> Self {
        Self::with(RunStatus::Succeeded, None)
    }

    /// The run failed with a code and a short text.
    #[must_use]
    pub fn failed(code: &str, text: &str) -> Self {
        Self::with(
            RunStatus::Failed,
            Some(Failure {
                code: code.to_owned(),
                text: text.to_owned(),
            }),
        )
    }

    /// The runtime stopped the run on request.
    #[must_use]
    pub fn cancelled() -> Self {
        Self::with(RunStatus::Cancelled, None)
    }

    /// Adds what the agent delivered.
    #[must_use]
    pub fn delivering(
        mut self,
        outcome: TicketOutcome,
        summary: &str,
        pull_requests: &[&str],
    ) -> Self {
        self.delivered = Some(outcome);
        self.result = Some(TicketResult {
            summary: summary.to_owned(),
            pull_requests: pull_requests.iter().map(|&pr| pr.to_owned()).collect(),
        });
        self
    }
}

/// Everything a runtime needs to run a claimed turn, and nothing else (D127).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunTask {
    /// The run, claimed.
    pub run: Run,
    /// Its ticket.
    pub ticket: Ticket,
    /// The project, with the profile of the agent that runs the ticket in place of its own
    /// (model, effort, limits, provider, runtime pin, label, system prompt; D138).
    pub project: Project,
    /// The agent that runs the ticket; none when no agent could be found for it.
    pub agent: Option<AgentName>,
    /// The messages the agent has not seen.
    pub messages: Vec<Message>,
    /// The provider session to resume.
    pub session: Option<String>,
    /// The lease.
    pub lease: Lease,
    /// The prompt pack (R4 fills it).
    pub prompt: PromptPack,
    /// The guardrails of the run (S8): the project's layer merged with its agent's
    /// ([`Guardrails::layered`]), as they were when it was claimed. The `limits` are already
    /// folded into `run.max_minutes`, `prompt.max_tokens` and the project's profile; `commands`
    /// and `network` are for the guard and the egress policy.
    pub guardrails: Guardrails,
    /// The image the agent's sandbox starts from (T3.7); none: the machine's image.
    pub sandbox_image: Option<String>,
    /// The MCP servers of the agent besides `fogon` (S7, T3.5).
    pub mcp_servers: Vec<McpServer>,
}

/// The guardrails of a run: the project's layer merged with its agent's (S8).
fn effective_guardrails(project: &Project, agent: Option<&Agent>) -> Guardrails {
    agent.map_or_else(
        || project.guardrails.clone(),
        |agent| Guardrails::layered(&project.guardrails, &agent.guardrails),
    )
}

/// The profile with the ceilings of the guardrails folded into its limits, so the watchdog and the
/// runtime enforce them as they enforce the profile's own.
fn capped(mut profile: AgentProfile, guardrails: &Guardrails) -> AgentProfile {
    if guardrails.limits.minutes.is_some() {
        profile.limits_minutes = Some(guardrails.limits.cap_minutes(profile.max_minutes()));
    }
    profile.limits_tokens = guardrails.limits.cap_tokens(profile.limits_tokens);
    profile
}

/// The answer to a heartbeat.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HeartbeatReply {
    /// The runs whose lease was renewed.
    pub renewed: Vec<RunId>,
    /// The runs to stop (a person cancelled them).
    pub cancel: Vec<RunId>,
    /// The runs the runtime no longer holds (`409 lease_lost`): it must kill their agents.
    pub lost: Vec<RunId>,
}

/// The answer to a batch of events.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventsAck {
    /// The last seq stored.
    pub acked_seq: u64,
    /// Whether a person asked to stop the run.
    pub cancel: bool,
}

/// What one step of the sweep writes and announces.
#[derive(Default)]
struct Step {
    changes: Changes,
    announce: Vec<DomainEvent>,
}

/// What one pass of the sweep did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Claimed runs that went back to the queue.
    pub requeued: Vec<RunId>,
    /// Claimed runs that ran out of attempts.
    pub failed: Vec<RunId>,
    /// Running runs whose runtime vanished.
    pub lost: Vec<RunId>,
    /// The new runs queued for lost ones (`retry_lost`).
    pub retried: Vec<RunId>,
    /// Runs the watchdog asked to stop.
    pub cancel_requested: Vec<RunId>,
}

/// The runs and tokens of one project, by state.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectStats {
    /// The project.
    pub project: String,
    /// Its runs.
    pub runs: u64,
    /// How many are in each state (`succeeded`, `failed`, ...).
    pub by_status: std::collections::BTreeMap<String, u64>,
    /// The tokens of all of them.
    pub usage: RunUsage,
}

/// The ports a [`ControlPlane`] runs over.
#[derive(Clone)]
pub struct Ports {
    /// Where the work lives.
    pub store: Arc<dyn WorkStore>,
    /// The time.
    pub clock: Arc<dyn Clock>,
    /// Where ids come from.
    pub ids: Arc<dyn IdSource>,
    /// Where domain events go.
    pub bus: Arc<dyn EventBus>,
    /// The long-poll's wake-up.
    pub waker: Arc<dyn QueueWaker>,
    /// The prompt seam of R4.
    pub prompts: Arc<dyn PromptSource>,
}

/// What a new agent takes in place of what its template gives (S12).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentOverrides {
    /// Instructions instead of the template's.
    pub instructions: Option<String>,
    /// Skills instead of the template's.
    pub skills: Option<Vec<String>>,
    /// A profile instead of the template's.
    pub profile: Option<AgentProfile>,
    /// A provider instead of the one of the profile (the template's, or `profile`).
    pub provider: Option<String>,
    /// A model instead of the one of the profile.
    pub model: Option<String>,
    /// A reasoning effort instead of the one of the profile.
    pub effort: Option<String>,
    /// How many runs may be active at once, instead of the template's.
    pub max_parallel_runs: Option<u32>,
    /// How it talks, instead of the template's.
    pub talk: Option<TalkConfig>,
    /// The model, effort and budget of its conversations (the template has none).
    pub talk_settings: Option<TalkSettings>,
    /// Guardrails instead of the template's.
    pub guardrails: Option<Guardrails>,
    /// The image of its sandboxes (the template has none).
    pub sandbox_image: Option<String>,
    /// MCP servers instead of none (the template has none).
    pub mcp_servers: Option<Vec<McpServer>>,
    /// Its harness, `lean` or `guided` (the template has none).
    pub harness: Option<String>,
    /// Where it may create tickets from a run (the template has none: the default of its level).
    pub can_create: Option<CanCreate>,
}

/// The control plane (D117): the use cases of the orchestrator over its ports.
#[derive(Clone)]
pub struct ControlPlane {
    store: Arc<dyn WorkStore>,
    clock: Arc<dyn Clock>,
    ids: Arc<dyn IdSource>,
    bus: Arc<dyn EventBus>,
    waker: Arc<dyn QueueWaker>,
    prompts: Arc<dyn PromptSource>,
    templates: Arc<dyn AgentTemplates>,
    pull_stats: Arc<dyn PullStats>,
}

impl ControlPlane {
    /// A control plane over its ports.
    #[must_use]
    pub fn new(ports: Ports) -> Self {
        let Ports {
            store,
            clock,
            ids,
            bus,
            waker,
            prompts,
        } = ports;
        Self {
            store,
            clock,
            ids,
            bus,
            waker,
            prompts,
            templates: Arc::new(NoAgentTemplates),
            pull_stats: Arc::new(NoPullStats),
        }
    }

    /// Where the size of a pull request is read to judge it against the `pr` guardrails; without
    /// one, a run under `pr` rules cannot link a pull request.
    #[must_use]
    pub fn with_pull_stats(mut self, stats: Arc<dyn PullStats>) -> Self {
        self.pull_stats = stats;
        self
    }

    /// The catalog agents are created from; without one, every creation is refused.
    #[must_use]
    pub fn with_templates(mut self, templates: Arc<dyn AgentTemplates>) -> Self {
        self.templates = templates;
        self
    }

    /// The agent template of that name.
    #[must_use]
    pub fn agent_template(&self, name: &str) -> Option<AgentTemplate> {
        self.templates.template(name)
    }

    /// The agent templates, by name.
    #[must_use]
    pub fn agent_templates(&self) -> Vec<AgentTemplate> {
        self.templates.templates()
    }

    // ---- workspaces

    /// Creates a workspace; one that exists is returned as it is.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn create_workspace(&self, name: WorkspaceName) -> Result<Workspace, WorkError> {
        if let Some(existing) = self.store.workspace(&name).await? {
            return Ok(existing);
        }
        let workspace = Workspace::new(name.clone(), self.clock.now_ms());
        self.store.put_workspace(&workspace).await?;
        // A concurrent creation may have won: answer with what the store holds.
        Ok(self.store.workspace(&name).await?.unwrap_or(workspace))
    }

    /// The workspaces, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspaces(&self) -> Result<Vec<Workspace>, WorkError> {
        self.store.workspaces().await
    }

    /// A workspace by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspace(&self, name: &WorkspaceName) -> Result<Option<Workspace>, WorkError> {
        self.store.workspace(name).await
    }

    // ---- projects

    /// Applies a project's configuration (create or update).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when its workspace does not exist; [`WorkError::Conflict`] when the
    /// key prefix is taken, or changes on a project with tickets.
    ///
    /// A project without a default agent gets one made from its profile (named after the
    /// project, see [`AgentName::derived_from`]); a project that has one keeps it, and the applied
    /// profile becomes that agent's profile. A run reads the profile of its ticket's agent (D138),
    /// which for the default agent is the one applied here.
    pub async fn apply_project(&self, mut project: Project) -> Result<(), WorkError> {
        let now = self.clock.now_ms();
        if let Some(stored) = self.store.project(&project.name).await? {
            if stored.workspace != project.workspace {
                // The name belongs to another workspace (D148): the store refuses it, and no agent
                // is made for a project that will not exist.
                return self.store.put_project(&project).await;
            }
            if project.default_agent.is_none() {
                project.default_agent = stored.default_agent;
            }
        }
        let existing = match &project.default_agent {
            Some(name) => self.store.agent(&project.workspace, name).await?,
            None => None,
        };
        // The project is written first, so a refused apply (a key prefix taken or changed with
        // tickets, an unknown workspace) leaves no agent behind and no agent changed.
        self.store.put_project(&project).await?;
        if let Some(mut agent) = existing {
            agent.profile = project.profile.clone();
            agent.updated_at = now;
            self.store.put_agent(&agent).await?;
        } else if project.default_agent.is_none() {
            let taken: std::collections::HashSet<String> = self
                .store
                .agents(&project.workspace)
                .await?
                .into_iter()
                .map(|agent| agent.name.to_string())
                .collect();
            let name = AgentName::derived_from(&project.name, |text| taken.contains(text));
            let agent = Agent::new(
                project.workspace.clone(),
                name.clone(),
                project.profile.clone(),
                now,
            );
            self.store.put_agent(&agent).await?;
            project.default_agent = Some(name);
            self.store.put_project(&project).await?;
        }
        Ok(())
    }

    // ---- agents

    /// Creates or updates an agent of a workspace. An agent that exists keeps its template and
    /// its creation time; the write time is now.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when its workspace does not exist.
    pub async fn put_agent(&self, mut agent: Agent) -> Result<Agent, WorkError> {
        let now = self.clock.now_ms();
        agent.created_at = now;
        agent.updated_at = now;
        self.store.put_agent(&agent).await?;
        Ok(self
            .store
            .agent(&agent.workspace, &agent.name)
            .await?
            .unwrap_or(agent))
    }

    /// Creates an agent from a template (S12): the generic one when none is named, so an agent is
    /// never born empty. The agent records the template it came from; later edits never change it.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] (`template`) for an unknown template or (`workspace`) for an unknown
    /// workspace; [`WorkError::Conflict`] when the workspace already has an agent of that name.
    pub async fn create_agent(
        &self,
        workspace: &WorkspaceName,
        name: AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError> {
        let wanted = template.unwrap_or(DEFAULT_TEMPLATE);
        let source = self
            .templates
            .template(wanted)
            .ok_or_else(|| WorkError::NotFound {
                kind: "template",
                id: crate::shared::domain::quote(wanted),
            })?;
        if self.store.agent(workspace, &name).await?.is_some() {
            return Err(WorkError::Conflict(format!(
                "the workspace {workspace} already has an agent named {name}"
            )));
        }
        let now = self.clock.now_ms();
        let mut profile = overrides.profile.unwrap_or(source.profile);
        if let Some(provider) = overrides.provider {
            profile.provider = provider;
        }
        if overrides.model.is_some() {
            profile.model = overrides.model;
        }
        if overrides.effort.is_some() {
            profile.effort = overrides.effort;
        }
        let mut agent = Agent::new(workspace.clone(), name, profile, now);
        agent.instructions = overrides.instructions.unwrap_or(source.instructions);
        agent.skills = overrides.skills.unwrap_or(source.skills);
        agent.max_parallel_runs = overrides.max_parallel_runs.or(source.max_parallel_runs);
        agent.talk = overrides.talk.unwrap_or(source.talk);
        agent.talk_settings = overrides.talk_settings.unwrap_or_default();
        agent.guardrails = overrides.guardrails.unwrap_or(source.guardrails);
        agent.sandbox_image = overrides.sandbox_image;
        agent.mcp_servers = overrides.mcp_servers.unwrap_or_default();
        agent.harness = overrides.harness;
        agent.can_create = overrides.can_create;
        agent.template = Some(source.name);
        self.store.put_agent(&agent).await?;
        Ok(self
            .store
            .agent(workspace, &agent.name)
            .await?
            .unwrap_or(agent))
    }

    /// An agent of a workspace by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<Option<Agent>, WorkError> {
        self.store.agent(workspace, name).await
    }

    /// The agents of a workspace, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn agents(&self, workspace: &WorkspaceName) -> Result<Vec<Agent>, WorkError> {
        self.store.agents(workspace).await
    }

    /// Deletes an agent.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such agent; [`WorkError::Conflict`] while a project
    /// names it as its default.
    pub async fn delete_agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<(), WorkError> {
        self.store.delete_agent(workspace, name).await?;
        // D152: its open conversations close as read-only history and a running turn stops.
        let now = self.clock.now_ms();
        for id in self
            .store
            .close_conversations_of_agent(workspace, name, now)
            .await?
        {
            self.cancel_turns_of(&id).await?;
        }
        Ok(())
    }

    /// Assigns an agent to a project of the same workspace; assigning twice changes nothing.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project does not exist in `workspace` or the agent is not
    /// in it.
    pub async fn assign_agent(
        &self,
        workspace: &WorkspaceName,
        project: &str,
        agent: &AgentName,
    ) -> Result<(), WorkError> {
        let project = self.project_in(workspace, project).await?;
        self.store.assign_agent(&project.name, agent).await
    }

    /// Makes an agent the default of a project, assigning it when it was not (a default is always
    /// assigned). The project's profile and the agent are not touched, so the next tickets run as
    /// that agent and the former default stays assigned.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project does not exist in `workspace` or the agent is not
    /// in it.
    pub async fn set_default_agent(
        &self,
        workspace: &WorkspaceName,
        project: &str,
        agent: &AgentName,
    ) -> Result<Project, WorkError> {
        let mut project = self.project_in(workspace, project).await?;
        project.default_agent = Some(agent.clone());
        // The store refuses an agent that is not in the workspace and assigns the default.
        self.store.put_project(&project).await?;
        self.project_in(workspace, &project.name).await
    }

    /// Takes an agent off a project.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project does not exist in `workspace` or the agent is not
    /// assigned to it; [`WorkError::Conflict`] for the project's default agent.
    pub async fn unassign_agent(
        &self,
        workspace: &WorkspaceName,
        project: &str,
        agent: &AgentName,
    ) -> Result<(), WorkError> {
        let project = self.project_in(workspace, project).await?;
        self.store.unassign_agent(&project.name, agent).await
    }

    /// The agents assigned to a project, by name.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project does not exist in `workspace`.
    pub async fn agents_of_project(
        &self,
        workspace: &WorkspaceName,
        project: &str,
    ) -> Result<Vec<AgentName>, WorkError> {
        let project = self.project_in(workspace, project).await?;
        self.store.agents_of_project(&project.name).await
    }

    /// The projects of `workspace` an agent is assigned to, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn projects_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<Vec<String>, WorkError> {
        self.store.projects_of_agent(workspace, agent).await
    }

    /// Gives a ticket to another agent of its project. The ticket starts that agent's work from
    /// a clean provider session; its earlier runs stay as they were.
    ///
    /// A run still in the queue belongs to the agent it was queued for (L51, D154), so it is
    /// cancelled and a new one is queued for the new agent, in the same write. A run that is
    /// claimed or running finishes with the agent that started it: the ticket does not move until
    /// it is over, and what follows (a follow-up, a retry) is queued for the agent the ticket names
    /// by then.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown ticket; [`WorkError::Conflict`] when the agent is not
    /// assigned to the ticket's project, or the ticket has a claimed or running run.
    pub async fn reassign_ticket(
        &self,
        key: &TicketKey,
        agent: &AgentName,
    ) -> Result<Ticket, WorkError> {
        let mut ticket = self.required_ticket(key).await?;
        let project = self.project(&ticket.project).await?;
        if !self
            .store
            .agents_of_project(&project.name)
            .await?
            .contains(agent)
        {
            return Err(WorkError::Conflict(format!(
                "the agent {agent} is not assigned to the project {}",
                project.name
            )));
        }
        let runs = self.store.runs_of_ticket(&ticket.id).await?;
        if runs.iter().any(|run| run.status.is_active()) {
            return Err(WorkError::Conflict(
                "the ticket has a run that is not over".to_owned(),
            ));
        }
        let now = self.clock.now_ms();
        ticket.reassign(agent.clone(), now);
        let mut changes = Changes {
            tickets: vec![ticket.clone()],
            ..Changes::default()
        };
        let mut cancelled = Vec::new();
        for mut run in runs
            .into_iter()
            .filter(|run| run.status == RunStatus::Queued)
        {
            run.cancel(now)?;
            cancelled.push((run.id.clone(), run.status));
            changes.runs.push(run);
        }
        let queued = if cancelled.is_empty() {
            None
        } else {
            let profile = self.profile_of(&project, Some(agent)).await?;
            let run = Run::enqueue(
                RunId::new(self.ids.next_id()),
                ticket.id.clone(),
                &project.name,
                &profile,
                now,
            )
            .for_agent(snapshot_of(Some(agent), &project));
            changes.new_runs.push(run.clone());
            Some(run)
        };
        self.store.commit(changes).await?;
        for (run, status) in cancelled {
            self.bus.publish(DomainEvent::RunFinished { run, status });
        }
        if let Some(run) = queued {
            self.bus.publish(DomainEvent::RunQueued {
                run: run.id,
                ticket: ticket.key.clone(),
            });
            self.waker.wake();
        }
        self.required_ticket(key).await
    }

    /// The projects applied.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        self.store.projects().await
    }

    /// The projects of one workspace, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn projects_in(&self, workspace: &WorkspaceName) -> Result<Vec<Project>, WorkError> {
        let mut projects = self.store.projects().await?;
        projects.retain(|project| project.workspace == *workspace);
        Ok(projects)
    }

    /// A project of `workspace`; one of another workspace answers as if it did not exist, so
    /// a caller of one workspace learns nothing of the others (D140).
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn project_in(
        &self,
        workspace: &WorkspaceName,
        name: &str,
    ) -> Result<Project, WorkError> {
        let project = self.project(name).await?;
        if project.workspace == *workspace {
            Ok(project)
        } else {
            Err(WorkError::NotFound {
                kind: "project",
                id: crate::shared::domain::quote(name),
            })
        }
    }

    /// A ticket of `workspace` by key; one of another answers as if it did not exist.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn ticket_in(
        &self,
        workspace: &WorkspaceName,
        key: &TicketKey,
    ) -> Result<Ticket, WorkError> {
        let ticket = self.required_ticket(key).await?;
        match self.project_in(workspace, &ticket.project).await {
            Ok(_) => Ok(ticket),
            Err(WorkError::NotFound { .. }) => Err(WorkError::NotFound {
                kind: "ticket",
                id: key.to_string(),
            }),
            Err(other) => Err(other),
        }
    }

    /// A run of `workspace` by id; one of another answers as if it did not exist.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn run_in(&self, workspace: &WorkspaceName, id: &RunId) -> Result<Run, WorkError> {
        let run = self.required_run(id).await?;
        match self.project_in(workspace, &run.project).await {
            Ok(_) => Ok(run),
            Err(WorkError::NotFound { .. }) => Err(WorkError::NotFound {
                kind: "run",
                id: id.to_string(),
            }),
            Err(other) => Err(other),
        }
    }

    /// The workspace a ticket belongs to (through its project); none when it is gone.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspace_of_ticket(
        &self,
        key: &TicketKey,
    ) -> Result<Option<WorkspaceName>, WorkError> {
        let Some(ticket) = self.store.ticket_by_key(key).await? else {
            return Ok(self
                .store
                .workspace_ticket_by_key(key)
                .await?
                .map(|ticket| ticket.workspace));
        };
        Ok(self
            .store
            .project(&ticket.project)
            .await?
            .map(|project| project.workspace))
    }

    /// The workspace a run belongs to (through its project); none when it is gone.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspace_of_run(&self, id: &RunId) -> Result<Option<WorkspaceName>, WorkError> {
        let Some(run) = self.store.run(id).await? else {
            return Ok(None);
        };
        Ok(self
            .store
            .project(&run.project)
            .await?
            .map(|project| project.workspace))
    }

    async fn project(&self, name: &str) -> Result<Project, WorkError> {
        self.store
            .project(name)
            .await?
            .ok_or_else(|| WorkError::NotFound {
                kind: "project",
                id: crate::shared::domain::quote(name),
            })
    }

    /// The agent that runs a ticket: the one it names, else the project's default. It is none
    /// for a ticket of a project with no agent, or whose agent is gone (defensive: applying a
    /// project and deleting an agent keep both from happening).
    async fn agent_for(
        &self,
        project: &Project,
        named: Option<&AgentName>,
    ) -> Result<Option<Agent>, WorkError> {
        for name in named.into_iter().chain(project.default_agent.as_ref()) {
            if let Some(agent) = self.store.agent(&project.workspace, name).await? {
                return Ok(Some(agent));
            }
        }
        Ok(None)
    }

    /// What a run of the ticket asks and is given: the profile of its agent, and the project's own
    /// only for a ticket with no agent to be found.
    async fn profile_of(
        &self,
        project: &Project,
        named: Option<&AgentName>,
    ) -> Result<AgentProfile, WorkError> {
        let agent = self.agent_for(project, named).await?;
        let guardrails = effective_guardrails(project, agent.as_ref());
        let profile = agent.map_or_else(|| project.profile.clone(), |agent| agent.profile);
        Ok(capped(profile, &guardrails))
    }

    // ---- tickets and messages

    /// A human message. Without a ticket it creates one (title: the first line) in `todo`; with
    /// one it continues the thread. Either way a run is queued unless one is already queued, and
    /// a done, blocked or in-review ticket goes back to `todo`. Posting twice with one submission id
    /// changes nothing the second time.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or ticket; [`WorkError::Domain`] for an
    /// empty or long text, or a cancelled ticket.
    #[allow(clippy::too_many_lines)] // one story: replay, create or reopen, queue, commit, announce
    pub async fn post_message(&self, post: PostMessage) -> Result<Posted, WorkError> {
        let project = self.project(&post.project).await?;
        if let Some(replay) = self.replay(&project.name, &post).await? {
            return Ok(replay);
        }
        let now = self.clock.now_ms();
        let mut changes = Changes::default();
        let existing = match &post.ticket {
            Some(key) => Some(self.required_ticket(key).await?),
            None => None,
        };
        let created = existing.is_none();
        let ticket_id = existing
            .as_ref()
            .map_or_else(|| TicketId::new(self.ids.next_id()), |t| t.id.clone());
        if created {
            let draft = TicketDraft {
                title: post.text.clone(),
                description: String::new(),
                origin: post.origin,
                status: TicketStatus::Todo,
            };
            changes.new_tickets.push(NewTicket {
                id: ticket_id.clone(),
                project: project.name.clone(),
                draft,
                agent: project.default_agent.clone(),
                conversation: None,
                creation: None,
                created_at: now,
            });
        }
        let message = NewMessage::new(
            MessageId::new(self.ids.next_id()),
            ticket_id.clone(),
            Author::Human,
            &post.text,
            now,
        )?
        .with_submission(post.submission_id.clone());
        let mut queue = true;
        let mut reopened = None;
        let mut moved = existing.clone();
        if let Some(ticket) = moved.as_mut() {
            (queue, reopened) = self.reopen(ticket, now).await?;
            // A chat opened empty is titled with the first line of what is said in it.
            let titled = ticket.origin == Origin::Chat && ticket.title == PLACEHOLDER_TITLE && {
                let title = crate::work::domain::title_from(&post.text);
                let differs = !title.is_empty() && title != ticket.title;
                if differs {
                    ticket.title = title;
                }
                differs
            };
            if reopened.is_some() || titled {
                changes.tickets.push(ticket.clone());
            }
        }
        let profile = self
            .profile_of(&project, existing.as_ref().and_then(|t| t.agent.as_ref()))
            .await?;
        let run = queue.then(|| {
            Run::enqueue(
                RunId::new(self.ids.next_id()),
                ticket_id.clone(),
                &project.name,
                &profile,
                now,
            )
            .for_agent(snapshot_of(
                existing.as_ref().and_then(|t| t.agent.as_ref()),
                &project,
            ))
        });
        changes.new_messages.push(message);
        changes.new_runs.extend(run.clone());
        let committed = match self.store.commit(changes).await {
            Ok(committed) => committed,
            // Another post with the same submission id won the race: answer with its result.
            Err(WorkError::Conflict(_)) if post.submission_id.is_some() => {
                return self
                    .replay(&project.name, &post)
                    .await?
                    .ok_or_else(|| WorkError::Conflict("the submission is taken".to_owned()));
            }
            Err(error) => return Err(error),
        };
        let stored =
            committed.messages.into_iter().next().ok_or_else(|| {
                WorkError::Corrupt("the store did not return the message".to_owned())
            })?;
        let ticket = committed
            .tickets
            .into_iter()
            .next()
            .or(moved)
            .ok_or_else(|| WorkError::Corrupt("the store did not return the ticket".to_owned()))?;
        let posted = Posted {
            ticket,
            message: stored,
            run,
            created,
            replayed: false,
        };
        self.announce(&posted, reopened);
        Ok(posted)
    }

    /// Gets a ticket ready for a new human message: whether a run must be queued (none is yet) and
    /// the state it left when it went back to `todo`.
    async fn reopen(
        &self,
        ticket: &mut Ticket,
        now: i64,
    ) -> Result<(bool, Option<TicketStatus>), WorkError> {
        let runs = self.store.runs_of_ticket(&ticket.id).await?;
        let queue = !runs.iter().any(|run| run.status == RunStatus::Queued);
        let from = ticket.status;
        if from == TicketStatus::Todo || from == TicketStatus::InProgress {
            return Ok((queue, None));
        }
        ticket.transition(TicketStatus::Todo, now)?;
        Ok((queue, Some(from)))
    }

    /// The earlier answer to a submission id a client already posted.
    async fn replay(&self, project: &str, post: &PostMessage) -> Result<Option<Posted>, WorkError> {
        let Some(submission) = &post.submission_id else {
            return Ok(None);
        };
        let Some(message) = self
            .store
            .message_by_submission(project, submission)
            .await?
        else {
            return Ok(None);
        };
        let ticket = self.required_ticket_by_id(&message.ticket).await?;
        if post.ticket.as_ref().is_some_and(|key| *key != ticket.key) {
            return Err(WorkError::Conflict(
                "the submission id belongs to another ticket".to_owned(),
            ));
        }
        Ok(Some(Posted {
            ticket,
            message,
            run: None,
            created: false,
            replayed: true,
        }))
    }

    /// Tells the bus what a posted message did.
    fn announce(&self, posted: &Posted, reopened_from: Option<TicketStatus>) {
        let key = posted.ticket.key.clone();
        if posted.created {
            self.bus.publish(DomainEvent::TicketCreated {
                ticket: key.clone(),
            });
        }
        if let Some(from) = reopened_from {
            self.bus.publish(DomainEvent::TicketStatusChanged {
                ticket: key.clone(),
                from,
                to: TicketStatus::Todo,
            });
        }
        self.bus.publish(DomainEvent::MessageAdded {
            ticket: key.clone(),
            seq: posted.message.seq,
        });
        if let Some(run) = &posted.run {
            self.bus.publish(DomainEvent::RunQueued {
                run: run.id.clone(),
                ticket: key,
            });
            self.waker.wake();
        }
    }

    /// Creates a ticket without a first message (CLI, API).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project.
    pub async fn create_ticket(&self, create: CreateTicket) -> Result<Posted, WorkError> {
        self.create_ticket_under(create, None).await
    }

    /// Creates a ticket that may be a child of a workspace ticket (S5, D142). The parent must be
    /// a workspace ticket of the project's workspace: a project ticket is never a parent (two
    /// levels only), and one of another workspace answers as if it did not exist.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or parent; [`WorkError::Domain`] when the
    /// parent is a project ticket (a child of a child) or the workspace ticket was cancelled.
    #[allow(clippy::too_many_lines)] // one story: parent, ticket, run, commit, announce
    pub async fn create_ticket_under(
        &self,
        create: CreateTicket,
        parent: Option<&TicketKey>,
    ) -> Result<Posted, WorkError> {
        self.create_ticket_with(create, parent, None, Vec::new())
            .await
    }

    /// Creates a ticket for an agent a trigger names (S13, T8.1) and queues its run, in one step with
    /// the record of the delivery that made it. The agent must be assigned to the project; its
    /// maximum of parallel runs applies to the run as to any other.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project; [`WorkError::Conflict`] when the agent is
    /// not assigned to the project or the delivery already made a ticket (nothing is written).
    pub async fn create_triggered_ticket(
        &self,
        create: CreateTicket,
        agent: &AgentName,
        trigger: &TriggerName,
        delivery: &str,
    ) -> Result<Posted, WorkError> {
        let project = self.project(&create.project).await?;
        if !self
            .store
            .agents_of_project(&project.name)
            .await?
            .contains(agent)
        {
            return Err(WorkError::Conflict(format!(
                "the agent {agent} is not assigned to the project {}",
                project.name
            )));
        }
        let record = TriggerDelivery {
            workspace: project.workspace.clone(),
            trigger: trigger.clone(),
            delivery: delivery.to_owned(),
            // Set to the new ticket's id below.
            ticket: TicketId::new(""),
            at: self.clock.now_ms(),
        };
        self.create_ticket_with(create, None, Some(agent), vec![record])
            .await
    }

    #[allow(clippy::too_many_lines)] // the one story of a new ticket, with or without a trigger
    async fn create_ticket_with(
        &self,
        create: CreateTicket,
        parent: Option<&TicketKey>,
        agent: Option<&AgentName>,
        deliveries: Vec<TriggerDelivery>,
    ) -> Result<Posted, WorkError> {
        let project = self.project(&create.project).await?;
        let parent = match parent {
            Some(key) => Some(self.parent_for(&project, key).await?),
            None => None,
        };
        let now = self.clock.now_ms();
        let id = TicketId::new(self.ids.next_id());
        let status = if create.send_to_work {
            TicketStatus::Todo
        } else {
            TicketStatus::Backlog
        };
        let mut changes = Changes::default();
        changes.new_tickets.push(NewTicket {
            id: id.clone(),
            project: project.name.clone(),
            draft: TicketDraft {
                title: create.title,
                description: create.description,
                origin: create.origin,
                status,
            },
            agent: agent.cloned().or_else(|| project.default_agent.clone()),
            conversation: None,
            creation: None,
            created_at: now,
        });
        if let Some(parent) = parent {
            changes.parents.push(ParentLink {
                child: id.clone(),
                parent: parent.id,
            });
        }
        for mut delivery in deliveries {
            delivery.ticket = id.clone();
            changes.trigger_deliveries.push(delivery);
        }
        let profile = self.profile_of(&project, agent).await?;
        let run = create.send_to_work.then(|| {
            Run::enqueue(
                RunId::new(self.ids.next_id()),
                id,
                &project.name,
                &profile,
                now,
            )
            .for_agent(snapshot_of(agent, &project))
        });
        changes.new_runs.extend(run.clone());
        let ticket = self
            .store
            .commit(changes)
            .await?
            .tickets
            .into_iter()
            .next()
            .ok_or_else(|| WorkError::Corrupt("the store did not return the ticket".to_owned()))?;
        self.bus.publish(DomainEvent::TicketCreated {
            ticket: ticket.key.clone(),
        });
        if let Some(run) = &run {
            self.bus.publish(DomainEvent::RunQueued {
                run: run.id.clone(),
                ticket: ticket.key.clone(),
            });
            self.waker.wake();
        }
        let message = Message {
            id: MessageId::new(""),
            ticket: ticket.id.clone(),
            seq: 0,
            author: Author::Human,
            text: String::new(),
            submission_id: None,
            created_at: now,
        };
        Ok(Posted {
            ticket,
            message,
            run,
            created: true,
            replayed: false,
        })
    }

    /// Sends a ticket to work: it goes to `todo` and a run is queued, unless one already is.
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Domain`] when the ticket cannot go to `todo`.
    pub async fn enqueue(&self, key: &TicketKey) -> Result<Run, WorkError> {
        let mut ticket = self.required_ticket(key).await?;
        let project = self.project(&ticket.project).await?;
        let runs = self.store.runs_of_ticket(&ticket.id).await?;
        if let Some(queued) = runs.into_iter().find(|run| run.status == RunStatus::Queued) {
            return Ok(queued);
        }
        let now = self.clock.now_ms();
        let from = ticket.status;
        let mut changes = Changes::default();
        if from != TicketStatus::Todo && from != TicketStatus::InProgress {
            ticket.transition(TicketStatus::Todo, now)?;
            changes.tickets.push(ticket.clone());
        }
        let profile = self.profile_of(&project, ticket.agent.as_ref()).await?;
        let run = Run::enqueue(
            RunId::new(self.ids.next_id()),
            ticket.id.clone(),
            &project.name,
            &profile,
            now,
        )
        .for_agent(snapshot_of(ticket.agent.as_ref(), &project));
        changes.new_runs.push(run.clone());
        self.store.commit(changes).await?;
        if from != ticket.status {
            self.bus.publish(DomainEvent::TicketStatusChanged {
                ticket: ticket.key.clone(),
                from,
                to: ticket.status,
            });
        }
        self.bus.publish(DomainEvent::RunQueued {
            run: run.id.clone(),
            ticket: ticket.key,
        });
        self.waker.wake();
        Ok(run)
    }

    /// A human moves a ticket along the table. Cancelling and sending to `todo` go through
    /// [`cancel_ticket`](Self::cancel_ticket) and [`enqueue`](Self::enqueue).
    ///
    /// # Errors
    /// [`WorkError::Domain`] for a move the table does not declare.
    pub async fn move_ticket(
        &self,
        key: &TicketKey,
        to: TicketStatus,
    ) -> Result<Ticket, WorkError> {
        match to {
            TicketStatus::Cancelled => self.cancel_ticket(key).await,
            TicketStatus::Todo => {
                self.enqueue(key).await?;
                self.required_ticket(key).await
            }
            _ => {
                let mut ticket = self.required_ticket(key).await?;
                let from = ticket.status;
                ticket.transition(to, self.clock.now_ms())?;
                self.store
                    .commit(Changes {
                        tickets: vec![ticket.clone()],
                        ..Changes::default()
                    })
                    .await?;
                self.bus.publish(DomainEvent::TicketStatusChanged {
                    ticket: ticket.key.clone(),
                    from,
                    to,
                });
                self.required_ticket(key).await
            }
        }
    }

    /// Cancels a ticket and its runs: queued and claimed ones end now, a running one is asked to
    /// stop (its runtime hears at the next heartbeat or events reply).
    ///
    /// # Errors
    /// [`WorkError::Domain`] when the ticket is done or already cancelled.
    pub async fn cancel_ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        let mut ticket = self.required_ticket(key).await?;
        let now = self.clock.now_ms();
        let from = ticket.status;
        ticket.transition(TicketStatus::Cancelled, now)?;
        let mut changes = Changes {
            tickets: vec![ticket.clone()],
            ..Changes::default()
        };
        let mut finished = Vec::new();
        for mut run in self.store.runs_of_ticket(&ticket.id).await? {
            if run.status.is_final() {
                continue;
            }
            if run.cancel(now)? == CancelEffect::Cancelled {
                finished.push((run.id.clone(), run.status));
            }
            changes.runs.push(run);
        }
        self.store.commit(changes).await?;
        self.bus.publish(DomainEvent::TicketStatusChanged {
            ticket: ticket.key.clone(),
            from,
            to: TicketStatus::Cancelled,
        });
        for (run, status) in finished {
            self.bus.publish(DomainEvent::RunFinished { run, status });
        }
        self.required_ticket(key).await
    }

    // ---- the runtime's side

    /// One claim in the `default` workspace (what local mode and every runtime from before
    /// workspaces use): [`claim_in`](Self::claim_in).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn claim_once(&self, request: &ClaimRequest) -> Result<Option<RunTask>, WorkError> {
        self.claim_in(&WorkspaceName::default(), request).await
    }

    /// One claim: the oldest eligible run for the runtime among the projects of `workspace`, or
    /// none. The workspace is the runtime's, from its authenticated registration, never from the
    /// request. The caller loops (the long-poll waits on [`QueueWaker::wait`] between tries).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn claim_in(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
    ) -> Result<Option<RunTask>, WorkError> {
        // A person is waiting on a conversation's turn: it goes before the queue of tickets. Only
        // a runtime that talks gets one: an older one would run it as a ticket's work.
        if request.free_slots > 0
            && request.talk
            && let Some(task) = self.claim_turn(workspace, request).await?
        {
            return Ok(Some(task));
        }
        let now = self.clock.now_ms();
        let Some(claimed) = self
            .store
            .claim_next(workspace, request, now, LEASE_TTL_MS)
            .await?
        else {
            return Ok(None);
        };
        let mut project = self.project(&claimed.ticket.project).await?;
        // The run is the agent's: its profile reaches the runtime in place of the project's.
        let agent = self
            .agent_for(
                &project,
                claimed.run.agent.as_ref().or(claimed.ticket.agent.as_ref()),
            )
            .await?;
        let guardrails = effective_guardrails(&project, agent.as_ref());
        if let Some(agent) = &agent {
            project.profile = agent.profile.clone();
        }
        // The ceilings of the guardrails bind the run the way the profile's do: through the
        // limits the runtime already enforces (S8).
        project.profile = capped(project.profile, &guardrails);
        let mut run = claimed.run;
        run.max_minutes = guardrails.limits.cap_minutes(run.max_minutes);
        let lease = run
            .lease
            .clone()
            .ok_or_else(|| WorkError::Corrupt("a claimed run has no lease".to_owned()))?;
        let messages: Vec<Message> = self
            .store
            .messages(
                &claimed.ticket.id,
                claimed.ticket.consumed_messages,
                TASK_MESSAGES,
            )
            .await?
            .into_iter()
            .filter(|message| message.seq <= run.messages_to)
            .collect();
        let mut prompt = self
            .prompts
            .pack_for(&claimed.ticket, &project, agent.as_ref(), &messages)
            .await?;
        prompt.max_tokens = guardrails.limits.cap_tokens(prompt.max_tokens);
        self.bus.publish(DomainEvent::TicketStatusChanged {
            ticket: claimed.ticket.key.clone(),
            from: TicketStatus::Todo,
            to: TicketStatus::InProgress,
        });
        let sandbox_image = agent.as_ref().and_then(|agent| agent.sandbox_image.clone());
        let mcp_servers = agent
            .as_ref()
            .map_or_else(Vec::new, |agent| agent.mcp_servers.clone());
        Ok(Some(RunTask {
            session: run.session_in.clone(),
            run,
            ticket: claimed.ticket,
            project,
            agent: agent.map(|agent| agent.name),
            messages,
            lease,
            prompt,
            guardrails,
            sandbox_image,
            mcp_servers,
        }))
    }

    /// Runs a read-modify-write use case again while another writer got between its read and its
    /// commit. The runtime's heartbeat renews the same run rows the executor starts, appends to
    /// and closes: without the retry a heartbeat landing in that gap failed the use case, and a
    /// run whose start failed sat claimed (its agent already killed) until its lease lapsed.
    async fn retrying<T, F, Fut>(&self, mut attempt: F) -> Result<T, WorkError>
    where
        F: FnMut() -> Fut,
        Fut: std::future::Future<Output = Result<T, WorkError>>,
    {
        let mut tries = 1;
        loop {
            match attempt().await {
                Err(WorkError::Conflict(_)) if tries < CONFLICT_TRIES => tries += 1,
                other => return other,
            }
        }
    }

    async fn held(&self, run: &RunId, runtime: &str) -> Result<Run, WorkError> {
        let lost = || WorkError::LeaseLost {
            run: run.to_string(),
        };
        let found = match self.store.run(run).await? {
            Some(found) => found,
            None => self.store.turn(run).await?.ok_or_else(lost)?,
        };
        if found.holds(runtime, self.clock.now_ms()) {
            Ok(found)
        } else {
            Err(lost())
        }
    }

    /// A heartbeat: renews the lease of every run the runtime holds and says which to stop and
    /// which it lost.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when a run changed under it (retry).
    pub async fn heartbeat(&self, runtime: &str) -> Result<HeartbeatReply, WorkError> {
        self.retrying(|| self.heartbeat_once(runtime)).await
    }

    async fn heartbeat_once(&self, runtime: &str) -> Result<HeartbeatReply, WorkError> {
        let now = self.clock.now_ms();
        let mut reply = HeartbeatReply::default();
        let mut changes = Changes::default();
        for mut run in self.store.runs_leased_by(runtime).await? {
            if !run.holds(runtime, now) {
                reply.lost.push(run.id);
                continue;
            }
            run.renew(now, LEASE_TTL_MS)?;
            if run.cancel_requested {
                reply.cancel.push(run.id.clone());
            }
            reply.renewed.push(run.id.clone());
            changes.runs.push(run);
        }
        self.store.commit(changes).await?;
        self.heartbeat_turns(runtime, now, &mut reply).await?;
        Ok(reply)
    }

    /// The agent starts: the run is `running` and the thread up to its claim counts as seen.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] unless `runtime` holds the run.
    pub async fn start(&self, run: &RunId, runtime: &str) -> Result<Run, WorkError> {
        self.retrying(|| self.start_once(run, runtime)).await
    }

    async fn start_once(&self, run: &RunId, runtime: &str) -> Result<Run, WorkError> {
        let mut held = self.held(run, runtime).await?;
        if held.is_turn() {
            return self.start_turn(held).await;
        }
        let mut ticket = self.required_ticket_by_id(&held.ticket).await?;
        held.start(self.clock.now_ms())?;
        ticket.consumed_messages = ticket.consumed_messages.max(held.messages_to);
        self.store
            .commit(Changes {
                runs: vec![held.clone()],
                tickets: vec![ticket],
                ..Changes::default()
            })
            .await?;
        self.bus.publish(DomainEvent::RunStarted {
            run: held.id.clone(),
        });
        self.required_run(run).await
    }

    /// An ordered batch of events (see [`accept_events`]). The reply renews the lease and carries
    /// a pending cancel. A `session` event pins the provider session to the runtime.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] unless `runtime` holds the run; [`WorkError::Domain`] with
    /// `SeqGap { expected_seq }` for a hole; a batch with a hole stores nothing.
    pub async fn append_events(
        &self,
        run: &RunId,
        runtime: &str,
        batch: &[RunEvent],
    ) -> Result<EventsAck, WorkError> {
        self.retrying(|| self.append_events_once(run, runtime, batch))
            .await
    }

    async fn append_events_once(
        &self,
        run: &RunId,
        runtime: &str,
        batch: &[RunEvent],
    ) -> Result<EventsAck, WorkError> {
        let held = self.held(run, runtime).await?;
        if held.is_turn() {
            return self.turn_events(held, batch).await;
        }
        let mut held = held;
        let last = self.store.last_event_seq(run).await?;
        // The run in the path decides: whatever run an event names, it belongs to this one.
        let batch: Vec<RunEvent> = batch
            .iter()
            .map(|e| RunEvent {
                run: run.clone(),
                ..e.clone()
            })
            .collect();
        let accepted = accept_events(last, &batch)?;
        let now = self.clock.now_ms();
        held.renew(now, LEASE_TTL_MS)?;
        let mut changes = Changes::default();
        let mut problems = 0;
        let mut session = None;
        for event in &accepted.fresh {
            match event.kind {
                EventKind::Session => session = Some(event.payload.clone()),
                EventKind::Problem => problems += 1,
                _ => {}
            }
        }
        if let Some(id) = session {
            let mut ticket = self.required_ticket_by_id(&held.ticket).await?;
            held.session_out = Some(id.clone());
            ticket.session = Some(TicketSession {
                id,
                runtime: runtime.to_owned(),
            });
            changes.tickets.push(ticket);
        }
        let cancel = held.cancel_requested;
        changes.runs.push(held);
        changes.events = accepted.fresh;
        self.store.commit(changes).await?;
        for _ in 0..problems {
            self.bus
                .publish(DomainEvent::ProblemReported { run: run.clone() });
        }
        Ok(EventsAck {
            acked_seq: accepted.acked_seq,
            cancel,
        })
    }

    /// The runtime closes the run. The ticket follows: delivery by `outcome` (default review), a
    /// failure or a stop that nobody asked for blocks it, a cancelled ticket stays cancelled, and a
    /// message that arrived meanwhile sends it back to `todo` for its queued run.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] unless `runtime` holds the run.
    pub async fn complete(
        &self,
        run: &RunId,
        runtime: &str,
        completion: Completion,
    ) -> Result<Run, WorkError> {
        self.retrying(|| self.complete_once(run, runtime, completion.clone()))
            .await
    }

    async fn complete_once(
        &self,
        run: &RunId,
        runtime: &str,
        completion: Completion,
    ) -> Result<Run, WorkError> {
        let mut held = self.held(run, runtime).await?;
        if held.is_turn() {
            return self.complete_turn(held, completion).await;
        }
        let now = self.clock.now_ms();
        let mut ticket = self.required_ticket_by_id(&held.ticket).await?;
        let session = completion.outcome.session.clone();
        held.finish(completion.outcome, now)?;
        let from = ticket.status;
        let mut moved = Vec::new();
        // Only a ticket still in progress follows the run: a human may have moved it meanwhile.
        if from == TicketStatus::InProgress {
            let to = match (held.status, completion.delivered) {
                (RunStatus::Succeeded, Some(TicketOutcome::Done)) => TicketStatus::Done,
                (RunStatus::Succeeded, Some(TicketOutcome::Blocked)) => TicketStatus::Blocked,
                (RunStatus::Succeeded, _) => TicketStatus::InReview,
                _ => TicketStatus::Blocked,
            };
            ticket.transition(to, now)?;
            moved.push(to);
            let queued = self
                .store
                .runs_of_ticket(&ticket.id)
                .await?
                .iter()
                .any(|r| r.status == RunStatus::Queued);
            if queued {
                ticket.transition(TicketStatus::Todo, now)?;
                moved.push(TicketStatus::Todo);
            }
        }
        // A delivery made with `deliver_result` already moved the ticket and wrote its result:
        // the closing text of the agent only stands in for a run that delivered nothing, and the
        // pull requests linked so far stay.
        if let Some(mut result) = completion.result
            && from == TicketStatus::InProgress
        {
            if let Some(old) = &ticket.result {
                for pr in &old.pull_requests {
                    if !result.pull_requests.contains(pr) {
                        result.pull_requests.push(pr.clone());
                    }
                }
            }
            ticket.result = Some(result);
        }
        if let Some(id) = session {
            ticket.session = Some(TicketSession {
                id,
                runtime: runtime.to_owned(),
            });
        }
        self.store
            .commit(Changes {
                runs: vec![held.clone()],
                tickets: vec![ticket.clone()],
                ..Changes::default()
            })
            .await?;
        let mut previous = from;
        for to in moved {
            self.bus.publish(DomainEvent::TicketStatusChanged {
                ticket: ticket.key.clone(),
                from: previous,
                to,
            });
            previous = to;
        }
        self.bus.publish(DomainEvent::RunFinished {
            run: held.id.clone(),
            status: held.status,
        });
        self.waker.wake();
        self.required_run(run).await
    }

    // ---- the agent's tools (D122)

    /// `deliver_result`: the agent says how its turn ends. The ticket moves now (`done`,
    /// `in_review` or `blocked`) and holds the result; closing the run later changes neither.
    ///
    /// # Errors
    /// [`WorkError::Domain`] when the ticket is not in progress or the text is empty or too long.
    pub async fn deliver_result(
        &self,
        run: &Run,
        outcome: TicketOutcome,
        summary: &str,
        pull_requests: &[String],
    ) -> Result<Ticket, WorkError> {
        let summary = summary.trim();
        if summary.is_empty() || summary.len() > MAX_RESULT_BYTES {
            return Err(DomainError::Invalid(format!(
                "the summary must have between 1 and {MAX_RESULT_BYTES} bytes"
            ))
            .into());
        }
        if pull_requests.len() > MAX_PULL_REQUESTS
            || pull_requests.iter().any(|url| !is_pull_request_url(url))
        {
            return Err(DomainError::Invalid(format!(
                "pull_requests takes up to {MAX_PULL_REQUESTS} http(s) URLs"
            ))
            .into());
        }
        let now = self.clock.now_ms();
        let mut ticket = self.required_ticket_by_id(&run.ticket).await?;
        let from = ticket.status;
        let to = match outcome {
            TicketOutcome::Done => TicketStatus::Done,
            TicketOutcome::Review => TicketStatus::InReview,
            TicketOutcome::Blocked => TicketStatus::Blocked,
        };
        ticket.transition(to, now)?;
        let mut moved = vec![to];
        if self
            .store
            .runs_of_ticket(&ticket.id)
            .await?
            .iter()
            .any(|r| r.status == RunStatus::Queued)
        {
            ticket.transition(TicketStatus::Todo, now)?;
            moved.push(TicketStatus::Todo);
        }
        let mut prs: Vec<String> = ticket
            .result
            .as_ref()
            .map_or_default(|r| r.pull_requests.clone());
        for url in pull_requests {
            if !prs.contains(url) {
                prs.push(url.clone());
            }
        }
        ticket.result = Some(TicketResult {
            summary: summary.to_owned(),
            pull_requests: prs,
        });
        self.store
            .commit(Changes {
                tickets: vec![ticket.clone()],
                ..Changes::default()
            })
            .await?;
        let mut previous = from;
        for to in moved {
            self.bus.publish(DomainEvent::TicketStatusChanged {
                ticket: ticket.key.clone(),
                from: previous,
                to,
            });
            previous = to;
        }
        self.waker.wake();
        self.required_ticket_by_id(&ticket.id).await
    }

    /// `link_pr`: records a pull request the agent opened on the ticket's result.
    ///
    /// With `pr` guardrails (S8, T4.3) the pull request is read first: one over `max_lines` or
    /// touching a protected path is not linked, the agent gets the reason as the tool's error, which the runtime records in the run's events as
    /// the tool's result. A pull request that cannot be read is not linked either.
    ///
    /// # Errors
    /// [`WorkError::Domain`] for a URL that is not http(s) or when the ticket has too many;
    /// [`WorkError::Forbidden`] for a pull request the guardrails refuse.
    pub async fn link_pull_request(&self, run: &Run, url: &str) -> Result<Ticket, WorkError> {
        if !is_pull_request_url(url) {
            return Err(
                DomainError::Invalid("the pull request must be an http(s) URL".to_owned()).into(),
            );
        }
        let mut ticket = self.required_ticket_by_id(&run.ticket).await?;
        let known = ticket
            .result
            .as_ref()
            .is_some_and(|r| r.pull_requests.iter().any(|known| known == url));
        if !known {
            self.check_pull_request_rules(run, &ticket, url).await?;
        }
        let result = ticket.result.get_or_insert_with(TicketResult::default);
        if !result.pull_requests.iter().any(|known| known == url) {
            if result.pull_requests.len() >= MAX_PULL_REQUESTS {
                return Err(DomainError::Invalid(format!(
                    "a ticket links up to {MAX_PULL_REQUESTS} pull requests"
                ))
                .into());
            }
            result.pull_requests.push(url.to_owned());
        }
        ticket.updated_at = self.clock.now_ms();
        self.store
            .commit(Changes {
                tickets: vec![ticket.clone()],
                ..Changes::default()
            })
            .await?;
        self.required_ticket_by_id(&ticket.id).await
    }

    /// The `pr` rules of the run's effective guardrails against the pull request at `url`.
    async fn check_pull_request_rules(
        &self,
        run: &Run,
        ticket: &Ticket,
        url: &str,
    ) -> Result<(), WorkError> {
        let project = self.project(&run.project).await?;
        let agent = self
            .agent_for(&project, run.agent.as_ref().or(ticket.agent.as_ref()))
            .await?;
        let rules = effective_guardrails(&project, agent.as_ref()).pr;
        if rules.is_empty() {
            return Ok(());
        }
        // The rules are the project's: a pull request opened on another repository would dodge them.
        let own = github_repo_of_pull(url).filter(|pull| {
            project
                .repos
                .iter()
                .filter_map(|repo| github_repo_of_remote(&repo.url))
                .any(|mine| mine == *pull)
        });
        if own.is_none() {
            let named = github_repo_of_pull(url)
                .map_or_else(|| url.to_owned(), |(o, r)| format!("{o}/{r}"));
            return Err(WorkError::Forbidden(format!(
                "pull request not linked: {named} is not a repository of the project, so guardrails.pr cannot be checked"
            )));
        }
        let why = match self.pull_stats.change_of(url).await {
            Ok(change) => rules.violations(&change).join("; and "),
            // Fail closed: a rule that cannot be checked is not a rule that passed.
            Err(e) => format!("its size cannot be checked against guardrails.pr ({e})"),
        };
        if why.is_empty() {
            return Ok(());
        }
        Err(WorkError::Forbidden(format!(
            "pull request not linked: {why}"
        )))
    }

    // ---- the sweep

    /// One pass over the leases (the host calls it every 10 s). A claimed run whose lease lapsed
    /// returns to the queue, one attempt later, or fails after three; a running one is lost, its
    /// ticket blocked with a `problem` event (a new run is queued instead when the profile asks
    /// `retry_lost`). The watchdog also asks a run past 150 % of its minutes to stop.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when a run changed under the pass (the next pass picks it up).
    pub async fn sweep_leases(&self) -> Result<SweepReport, WorkError> {
        let now = self.clock.now_ms();
        let mut report = SweepReport::default();
        for mut run in self
            .store
            .runs_in(&[RunStatus::Claimed, RunStatus::Running])
            .await?
        {
            let verdict = match expiry(&run, now) {
                Some(verdict) => Some(verdict),
                None if run.past_watchdog(now) => {
                    run.cancel(now)?;
                    report.cancel_requested.push(run.id.clone());
                    None
                }
                None => continue,
            };
            let mut step = Step::default();
            if let Some(verdict) = verdict {
                self.settle(&mut run, verdict, &mut step, &mut report)
                    .await?;
            }
            if run.status.is_final() {
                step.announce.push(DomainEvent::RunFinished {
                    run: run.id.clone(),
                    status: run.status,
                });
            }
            step.changes.runs.push(run);
            self.store.commit(step.changes).await?;
            for event in step.announce {
                self.bus.publish(event);
            }
        }
        self.sweep_turns(None, &mut report).await?;
        if !report.requeued.is_empty() || !report.retried.is_empty() {
            self.waker.wake();
        }
        Ok(report)
    }

    /// Applies one expiry verdict to a run: requeue, exhaust, or lose it (and block or retry).
    async fn settle(
        &self,
        run: &mut Run,
        verdict: Expiry,
        step: &mut Step,
        report: &mut SweepReport,
    ) -> Result<(), WorkError> {
        let now = self.clock.now_ms();
        let mut ticket = self.required_ticket_by_id(&run.ticket).await?;
        match verdict {
            Expiry::Requeue => {
                run.requeue()?;
                report.requeued.push(run.id.clone());
            }
            Expiry::Exhausted => {
                run.exhaust(now)?;
                self.block(step, &mut ticket, run, now).await?;
                report.failed.push(run.id.clone());
            }
            Expiry::Lost { retry } => {
                run.lose(now)?;
                if retry {
                    let next = run.retry(RunId::new(self.ids.next_id()), now);
                    report.retried.push(next.id.clone());
                    step.changes.new_runs.push(next);
                    let seq = self.store.last_event_seq(&run.id).await? + 1;
                    step.changes.events.push(RunEvent::new(
                        run.id.clone(),
                        seq,
                        now,
                        EventKind::Problem,
                        "the runtime was lost; the run is queued again",
                    ));
                } else {
                    self.block(step, &mut ticket, run, now).await?;
                }
                step.announce.push(DomainEvent::ProblemReported {
                    run: run.id.clone(),
                });
                report.lost.push(run.id.clone());
            }
        }
        Ok(())
    }

    /// A runtime leaves (deregisters): the runs it holds stop being its own, as if their leases had
    /// lapsed now. A claimed run returns to the queue (or fails after three attempts); a running
    /// one is lost, as the sweep does it.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when a run changed under it.
    pub async fn release_runtime(&self, runtime: &str) -> Result<SweepReport, WorkError> {
        let mut report = SweepReport::default();
        for mut run in self.store.runs_leased_by(runtime).await? {
            let verdict = match run.status {
                RunStatus::Claimed if run.attempt < MAX_ATTEMPTS => Expiry::Requeue,
                RunStatus::Claimed => Expiry::Exhausted,
                _ => Expiry::Lost {
                    retry: run.retry_lost && run.attempt < MAX_ATTEMPTS,
                },
            };
            let mut step = Step::default();
            self.settle(&mut run, verdict, &mut step, &mut report)
                .await?;
            if run.status.is_final() {
                step.announce.push(DomainEvent::RunFinished {
                    run: run.id.clone(),
                    status: run.status,
                });
            }
            step.changes.runs.push(run);
            self.store.commit(step.changes).await?;
            for event in step.announce {
                self.bus.publish(event);
            }
        }
        self.sweep_turns(Some(runtime), &mut report).await?;
        if !report.requeued.is_empty() || !report.retried.is_empty() {
            self.waker.wake();
        }
        Ok(report)
    }

    /// The run, when `runtime` holds its lease now: the check of every runtime call.
    ///
    /// # Errors
    /// [`WorkError::LeaseLost`] when it does not.
    pub async fn held_run(&self, run: &RunId, runtime: &str) -> Result<Run, WorkError> {
        self.held(run, runtime).await
    }

    /// The agent a run works as: the one it was queued for (L51, D154). A run from before that was
    /// recorded and that no migration could place falls back to what its ticket names, else its
    /// project's default. None when neither exists.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when such a run's ticket is gone; [`WorkError::Unavailable`].
    pub async fn agent_of_run(&self, run: &Run) -> Result<Option<AgentName>, WorkError> {
        if run.agent.is_some() {
            return Ok(run.agent.clone());
        }
        let ticket = self
            .store
            .ticket(&run.ticket)
            .await?
            .ok_or_else(|| WorkError::NotFound {
                kind: "ticket",
                id: run.ticket.to_string(),
            })?;
        let default = self
            .store
            .project(&run.project)
            .await?
            .and_then(|project| project.default_agent);
        Ok(crate::work::domain::agent_of(&ticket, default.as_ref()))
    }

    /// Runs and tokens by project and state, the source of `GET /v1/stats`.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn stats(&self) -> Result<Vec<ProjectStats>, WorkError> {
        self.stats_of(None).await
    }

    /// [`stats`](Self::stats) of the projects of one workspace.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn stats_in(
        &self,
        workspace: &WorkspaceName,
    ) -> Result<Vec<ProjectStats>, WorkError> {
        self.stats_of(Some(workspace)).await
    }

    async fn stats_of(
        &self,
        workspace: Option<&WorkspaceName>,
    ) -> Result<Vec<ProjectStats>, WorkError> {
        let mut runs = self.store.runs_in(&RunStatus::ALL).await?;
        if let Some(workspace) = workspace {
            let own: std::collections::HashSet<String> = self
                .projects_in(workspace)
                .await?
                .into_iter()
                .map(|project| project.name)
                .collect();
            runs.retain(|run| own.contains(&run.project));
        }
        let mut by_project: std::collections::BTreeMap<String, ProjectStats> =
            std::collections::BTreeMap::new();
        for run in runs {
            let entry = by_project
                .entry(run.project.clone())
                .or_insert_with(|| ProjectStats {
                    project: run.project.clone(),
                    ..ProjectStats::default()
                });
            entry.runs += 1;
            *entry
                .by_status
                .entry(run.status.as_str().to_owned())
                .or_default() += 1;
            entry.usage.input_tokens += run.usage.input_tokens;
            entry.usage.output_tokens += run.usage.output_tokens;
            entry.usage.cache_read_tokens += run.usage.cache_read_tokens;
            entry.usage.cache_creation_tokens += run.usage.cache_creation_tokens;
        }
        Ok(by_project.into_values().collect())
    }

    /// Blocks the ticket of a run that ended without a person's say, with a `problem` event.
    async fn block(
        &self,
        step: &mut Step,
        ticket: &mut Ticket,
        run: &Run,
        now: i64,
    ) -> Result<(), WorkError> {
        let from = ticket.status;
        if from == TicketStatus::InProgress {
            ticket.transition(TicketStatus::Blocked, now)?;
            step.changes.tickets.push(ticket.clone());
            step.announce.push(DomainEvent::TicketStatusChanged {
                ticket: ticket.key.clone(),
                from,
                to: TicketStatus::Blocked,
            });
            // A follow-up already waits in the queue: the ticket goes back to `todo` for it, or
            // no runtime could ever claim that run.
            let queued = self
                .store
                .runs_of_ticket(&ticket.id)
                .await?
                .iter()
                .any(|r| r.status == RunStatus::Queued);
            if queued {
                ticket.transition(TicketStatus::Todo, now)?;
                step.changes.tickets.clear();
                step.changes.tickets.push(ticket.clone());
                step.announce.push(DomainEvent::TicketStatusChanged {
                    ticket: ticket.key.clone(),
                    from: TicketStatus::Blocked,
                    to: TicketStatus::Todo,
                });
            }
        }
        let seq = self.store.last_event_seq(&run.id).await? + 1;
        let text = run
            .failure
            .as_ref()
            .map_or("the run ended", |failure| failure.text.as_str());
        step.changes.events.push(RunEvent::new(
            run.id.clone(),
            seq,
            now,
            EventKind::Problem,
            text,
        ));
        Ok(())
    }

    // ---- read models

    async fn required_ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        if let Some(ticket) = self.store.ticket_by_key(key).await? {
            return Ok(ticket);
        }
        // A workspace ticket is no ticket of a project: it has no run, no thread and no agent
        // session, so nothing that works on tickets reaches it (S5, T7.3).
        if self.store.workspace_ticket_by_key(key).await?.is_some() {
            return Err(WorkError::Conflict(format!(
                "{key} is a workspace ticket: it gets no code run, thread or agent (workspace \
                 agents get a read-only sandbox in T7.3); read it with the workspace tickets"
            )));
        }
        Err(WorkError::NotFound {
            kind: "ticket",
            id: key.to_string(),
        })
    }

    /// A ticket by id.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn ticket_by_id(&self, id: &TicketId) -> Result<Ticket, WorkError> {
        self.required_ticket_by_id(id).await
    }

    async fn required_ticket_by_id(&self, id: &TicketId) -> Result<Ticket, WorkError> {
        self.store
            .ticket(id)
            .await?
            .ok_or_else(|| WorkError::NotFound {
                kind: "ticket",
                id: id.to_string(),
            })
    }

    async fn required_run(&self, id: &RunId) -> Result<Run, WorkError> {
        let found = match self.store.run(id).await? {
            Some(found) => Some(found),
            None => self.store.turn(id).await?,
        };
        found.ok_or_else(|| WorkError::NotFound {
            kind: "run",
            id: id.to_string(),
        })
    }

    /// A ticket by key.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        self.required_ticket(key).await
    }

    /// Tickets, newest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn tickets(
        &self,
        filter: &TicketFilter,
        limit: u32,
    ) -> Result<Vec<Ticket>, WorkError> {
        self.store.tickets(filter, limit).await
    }

    /// The messages of a ticket after `after`.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn thread(
        &self,
        key: &TicketKey,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError> {
        let ticket = self.required_ticket(key).await?;
        self.store.messages(&ticket.id, after, limit).await
    }

    /// The runs of a ticket, oldest first.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn runs(&self, key: &TicketKey) -> Result<Vec<Run>, WorkError> {
        let ticket = self.required_ticket(key).await?;
        self.store.runs_of_ticket(&ticket.id).await
    }

    /// A run by id.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn run(&self, id: &RunId) -> Result<Run, WorkError> {
        self.required_run(id).await
    }

    /// The events of a run after `after`.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn run_events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError> {
        self.store.events(run, after, limit).await
    }
}

/// `(owner, repo)` of a `https://github.com/<owner>/<repo>/pull/<n>` URL, lowercased.
fn github_repo_of_pull(url: &str) -> Option<(String, String)> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, repo, pull, number) = (parts.next()?, parts.next()?, parts.next()?, parts.next()?);
    (pull == "pull" && !number.is_empty() && !owner.is_empty() && !repo.is_empty())
        .then(|| (owner.to_lowercase(), repo.to_lowercase()))
}

/// `(owner, repo)` of a GitHub remote (`https://github.com/o/r(.git)` or `git@github.com:o/r(.git)`),
/// lowercased; `None` for any other host.
fn github_repo_of_remote(remote: &str) -> Option<(String, String)> {
    let path = remote
        .strip_prefix("https://github.com/")
        .or_else(|| remote.strip_prefix("git@github.com:"))
        .or_else(|| remote.strip_prefix("ssh://git@github.com/"))?;
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    let (owner, repo) = path.split_once('/')?;
    (!owner.is_empty() && !repo.is_empty() && !repo.contains('/'))
        .then(|| (owner.to_lowercase(), repo.to_lowercase()))
}
