//! The output ports of the control plane. Adapters implement them: `fogon-sqlite` the store, the
//! entry points the clock, the ids, the bus and the waker. [`crate::work::testing`] has doubles.

use async_trait::async_trait;

use super::error::WorkError;
use crate::work::domain::{
    Agent, AgentName, AgentTemplate, ClaimRequest, Conversation, ConversationId,
    ConversationMessage, Creation, KeyPrefix, Message, NewConversationMessage, NewMessage, Project,
    ProposalId, ProposalStatus, PullChange, Run, RunEvent, RunId, RunStatus, Ticket, TicketDraft,
    TicketId, TicketKey, TicketProposal, TicketStatus, TriggerName, Workspace, WorkspaceName,
    WorkspaceTicket,
};
use crate::work::runtime::{ToolCall, ToolReply};

/// A ticket to create: the store gives it the next number of its project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewTicket {
    /// Its id.
    pub id: TicketId,
    /// The project's name.
    pub project: String,
    /// What it starts from.
    pub draft: TicketDraft,
    /// The agent that takes it: the project's default (D138).
    pub agent: Option<AgentName>,
    /// The conversation whose confirmed proposal makes it (S9, T5.4); none for any other ticket.
    pub conversation: Option<ConversationId>,
    /// The agent, run and chain depth when an agent makes it (origin `agent`, T7.2); none for
    /// any other ticket.
    pub creation: Option<Creation>,
    /// When, Unix milliseconds.
    pub created_at: i64,
}

/// A workspace ticket to create (S5, D142): the store gives it the next number of its workspace's
/// own counter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewWorkspaceTicket {
    /// Its id.
    pub id: TicketId,
    /// The workspace it belongs to; it must have a key prefix.
    pub workspace: WorkspaceName,
    /// What it starts from.
    pub draft: TicketDraft,
    /// The conversation whose confirmed proposal makes it; none for any other ticket.
    pub conversation: Option<ConversationId>,
    /// The agent, run and chain depth when an agent makes it (origin `agent`, T7.2); none for
    /// any other ticket.
    pub creation: Option<Creation>,
    /// When, Unix milliseconds.
    pub created_at: i64,
}

/// A project ticket that becomes a child of a workspace ticket, in the same step as the tickets
/// are written (S5): the store refuses a child that is not a project ticket, a parent that is not
/// a workspace ticket, two different workspaces, and a ticket that already has a parent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParentLink {
    /// The project ticket.
    pub child: TicketId,
    /// The workspace ticket.
    pub parent: TicketId,
}

/// Everything one use case changes, applied as one atomic step. Updated tickets and runs carry the
/// `rev` they were read with: a stale one is a [`WorkError::Conflict`] and nothing is written.
#[derive(Debug, Clone, Default)]
pub struct Changes {
    /// Tickets to create (they get their number here).
    pub new_tickets: Vec<NewTicket>,
    /// Tickets to update.
    pub tickets: Vec<Ticket>,
    /// Messages to add (they get their place in the thread here).
    pub new_messages: Vec<NewMessage>,
    /// Runs to create.
    pub new_runs: Vec<Run>,
    /// Runs to update.
    pub runs: Vec<Run>,
    /// Events to append; `(run, seq)` is unique, a repeat is a conflict.
    pub events: Vec<RunEvent>,
    /// Proposals a person decides in this same step (S9, T5.4): a decision of a proposal that is
    /// no longer pending is a [`WorkError::Conflict`] and nothing is written, so two confirmations
    /// never make two sets of tickets.
    pub proposal_decisions: Vec<ProposalDecision>,
    /// Workspace tickets to create (they get their number from the workspace's counter), before
    /// the project tickets, so a child can name a parent made in the same step.
    pub new_workspace_tickets: Vec<NewWorkspaceTicket>,
    /// Workspace tickets to update, with the `rev` they were read with.
    pub workspace_tickets: Vec<WorkspaceTicket>,
    /// Children to link to their parent, after every ticket is written.
    pub parents: Vec<ParentLink>,
    /// Deliveries of a trigger that made a ticket in this same step (S13, T8.1): the same
    /// delivery of the same trigger twice is a [`WorkError::Conflict`] and nothing is written, so
    /// a redelivery never makes a second ticket.
    pub trigger_deliveries: Vec<TriggerDelivery>,
    /// A guard checked in the same serialized write as the tickets (D160): when the tickets this
    /// step creates would leave the run with more than this many made by it, nothing is written
    /// and the step is a [`WorkError::Conflict`]. Calls that all passed a read first still cannot
    /// pass the cap together.
    pub created_by_run_at_most: Option<(RunId, u32)>,
}

/// The record that a delivery of a trigger made a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TriggerDelivery {
    /// The workspace of the trigger.
    pub workspace: WorkspaceName,
    /// The trigger.
    pub trigger: TriggerName,
    /// The delivery id the source gave.
    pub delivery: String,
    /// The ticket it made (created in the same step).
    pub ticket: TicketId,
    /// When, Unix milliseconds.
    pub at: i64,
}

/// A person's decision on a pending proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalDecision {
    /// The proposal.
    pub id: ProposalId,
    /// `Confirmed` or `Rejected`.
    pub status: ProposalStatus,
    /// The tickets a confirmation creates in the same step, in order.
    pub tickets: Vec<TicketId>,
    /// When, Unix milliseconds.
    pub at: i64,
}

/// What a [`Changes`] created.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Committed {
    /// The new tickets, with their keys.
    pub tickets: Vec<Ticket>,
    /// The new messages, numbered.
    pub messages: Vec<Message>,
    /// The new workspace tickets, with their keys.
    pub workspace_tickets: Vec<WorkspaceTicket>,
}

/// A run taken from the queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claimed {
    /// The run, claimed with its lease.
    pub run: Run,
    /// Its ticket, in progress.
    pub ticket: Ticket,
}

/// Which tickets to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TicketFilter {
    /// Only this project's.
    pub project: Option<String>,
    /// Only in this state.
    pub status: Option<TicketStatus>,
}

/// Which conversations to list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationFilter {
    /// Only this agent's.
    pub agent: Option<AgentName>,
    /// Only about this project.
    pub project: Option<String>,
}

/// Where the orchestrator's work lives (D123). SQL, if any, never leaves the adapter.
#[async_trait]
pub trait WorkStore: Send + Sync {
    /// Creates a workspace; one that exists is left as it is, so the call is idempotent. The
    /// `default` workspace exists from the start.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn put_workspace(&self, workspace: &Workspace) -> Result<(), WorkError>;

    /// A workspace by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn workspace(&self, name: &WorkspaceName) -> Result<Option<Workspace>, WorkError>;

    /// Every workspace, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn workspaces(&self) -> Result<Vec<Workspace>, WorkError>;

    /// Sets or clears the prefix of a workspace's own tickets (S5, D142).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown workspace; [`WorkError::Conflict`] when another
    /// workspace or any project has the prefix, or when the workspace has tickets and the prefix
    /// would change.
    async fn set_workspace_key_prefix(
        &self,
        name: &WorkspaceName,
        prefix: Option<&KeyPrefix>,
    ) -> Result<(), WorkError>;

    /// A workspace ticket by id.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn workspace_ticket(&self, id: &TicketId) -> Result<Option<WorkspaceTicket>, WorkError>;

    /// A workspace ticket by key.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn workspace_ticket_by_key(
        &self,
        key: &TicketKey,
    ) -> Result<Option<WorkspaceTicket>, WorkError>;

    /// The tickets of a workspace, newest first, at most `limit`.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn workspace_tickets(
        &self,
        workspace: &WorkspaceName,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicket>, WorkError>;

    /// The project tickets that are children of a workspace ticket, oldest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn children_of(&self, parent: &TicketKey) -> Result<Vec<Ticket>, WorkError>;

    /// How many tickets, of projects and of workspaces, a run has made as an agent (D160).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn tickets_created_by_run(&self, run: &RunId) -> Result<u32, WorkError>;

    /// Creates or updates an agent, keyed by (workspace, name). An agent that exists keeps its
    /// `template` and `created_at`; everything else is replaced (D138).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when its workspace does not exist; [`WorkError::Unavailable`].
    async fn put_agent(&self, agent: &Agent) -> Result<(), WorkError>;

    /// An agent of a workspace by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<Option<Agent>, WorkError>;

    /// The agents of a workspace, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn agents(&self, workspace: &WorkspaceName) -> Result<Vec<Agent>, WorkError>;

    /// Deletes an agent.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such agent; [`WorkError::Conflict`] while a project
    /// of the workspace names it as its default; [`WorkError::Unavailable`]. Its assignments go
    /// with it, and the tickets that named it name no agent.
    async fn delete_agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<(), WorkError>;

    /// Assigns an agent of the project's workspace to the project. One already assigned stays so:
    /// the call is idempotent. A project's default agent is assigned from the moment it is
    /// written, with no call.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project does not exist, or the agent is not in the
    /// project's workspace; [`WorkError::Unavailable`].
    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError>;

    /// Takes an agent off a project. Tickets that already name it keep it; only new assignments
    /// are checked against what is assigned.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project does not exist or the agent is not assigned to
    /// it; [`WorkError::Conflict`] for the project's default agent; [`WorkError::Unavailable`].
    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError>;

    /// The agents assigned to a project, by name; none for a project that does not exist.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn agents_of_project(&self, project: &str) -> Result<Vec<AgentName>, WorkError>;

    /// The names of the projects of `workspace` that an agent is assigned to, sorted.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn projects_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<Vec<String>, WorkError>;

    /// Creates or updates a project. Names and key prefixes are unique across the whole
    /// orchestrator, not per workspace (D148).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when its workspace does not exist, or the agent it names as its
    /// default is not in that workspace; [`WorkError::Conflict`] when
    /// another project has the key prefix, the name is taken by a project of another workspace, or
    /// the prefix changes while the project has tickets; [`WorkError::Unavailable`].
    async fn put_project(&self, project: &Project) -> Result<(), WorkError>;

    /// A project by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn project(&self, name: &str) -> Result<Option<Project>, WorkError>;

    /// Every project, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn projects(&self) -> Result<Vec<Project>, WorkError>;

    /// Applies the changes all or nothing, in this order: new tickets, messages, runs, updates,
    /// events.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] for a stale `rev`, a repeated `(run, seq)` or a taken submission id;
    /// [`WorkError::NotFound`] for a ticket or run that is not there.
    async fn commit(&self, changes: Changes) -> Result<Committed, WorkError>;

    /// Takes the next run for a runtime, atomically: two concurrent claims never get the same run.
    /// The store loads the queue, asks [`crate::work::domain::plan`] which run, and applies
    /// [`crate::work::domain::apply_claim`], in one transaction (`FOR UPDATE SKIP LOCKED` on
    /// Postgres). Only runs of projects in `workspace` qualify: a runtime belongs to one (D140).
    /// `None` when nothing qualifies.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn claim_next(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
        now: i64,
        lease_ttl_ms: i64,
    ) -> Result<Option<Claimed>, WorkError>;

    /// A ticket by id.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn ticket(&self, id: &TicketId) -> Result<Option<Ticket>, WorkError>;

    /// A ticket by key.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn ticket_by_key(&self, key: &TicketKey) -> Result<Option<Ticket>, WorkError>;

    /// Tickets, newest first (`created_at`, then id).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn tickets(&self, filter: &TicketFilter, limit: u32) -> Result<Vec<Ticket>, WorkError>;

    /// Messages of a ticket with `seq` above `after`, in order.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn messages(
        &self,
        ticket: &TicketId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError>;

    /// The message a client already posted with this submission id in a project.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn message_by_submission(
        &self,
        project: &str,
        submission_id: &str,
    ) -> Result<Option<Message>, WorkError>;

    /// Stores a new conversation (S9). Its agent must exist in its workspace, and its project, if
    /// it has one, must be a project of that workspace.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for a workspace, agent or project that is not there (or is in
    /// another workspace); [`WorkError::Conflict`] when the id is taken; [`WorkError::Unavailable`].
    async fn open_conversation(&self, conversation: &Conversation) -> Result<(), WorkError>;

    /// A conversation by id, whatever its workspace (the caller checks it).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn conversation(&self, id: &ConversationId) -> Result<Option<Conversation>, WorkError>;

    /// The conversations of a workspace matching `filter`, most recently updated first (then by
    /// id), at most `limit`.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn conversations(
        &self,
        workspace: &WorkspaceName,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError>;

    /// Appends a message to an open conversation, numbering it after the last one, and moves the
    /// conversation's `updated_at` to the message's time. It never touches a ticket or a run.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown conversation; [`WorkError::Conflict`] when it is
    /// closed.
    async fn append_conversation_message(
        &self,
        message: NewConversationMessage,
    ) -> Result<ConversationMessage, WorkError>;

    /// The messages of a conversation with `seq` above `after`, in order.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn conversation_messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError>;

    /// Stores the provider session of a conversation (T5.2 writes it after the first turn).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown conversation; [`WorkError::Conflict`] when it is
    /// closed.
    async fn set_conversation_session(
        &self,
        id: &ConversationId,
        session: &str,
        now: i64,
    ) -> Result<Conversation, WorkError>;

    /// Closes a conversation; closing a closed one changes nothing.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown conversation.
    async fn close_conversation(
        &self,
        id: &ConversationId,
        now: i64,
    ) -> Result<Conversation, WorkError>;

    /// Closes every open conversation of an agent that was deleted (D152) and marks all its
    /// conversations `agent_deleted`, so a new agent of the same name never takes them. Returns
    /// the ids of the ones that were open.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn close_conversations_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
        now: i64,
    ) -> Result<Vec<ConversationId>, WorkError>;

    /// Stores a pending proposal of an open conversation (S9, T5.4).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown conversation; [`WorkError::Conflict`] when the
    /// conversation is closed, the id is taken, or it already has the most pending proposals.
    async fn add_proposal(&self, proposal: &TicketProposal) -> Result<(), WorkError>;

    /// The proposals of a conversation, oldest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn proposals_of(
        &self,
        conversation: &ConversationId,
    ) -> Result<Vec<TicketProposal>, WorkError>;

    /// A proposal by id.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn proposal(&self, id: &ProposalId) -> Result<Option<TicketProposal>, WorkError>;

    /// A run by id.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn run(&self, id: &RunId) -> Result<Option<Run>, WorkError>;

    /// Queues a turn of a conversation (S9, T5.2), unless the conversation already has one queued,
    /// claimed or running: one turn at a time per conversation. `false` when one is active and
    /// nothing was stored. The check and the insert are one atomic step.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown conversation; [`WorkError::Unavailable`].
    async fn queue_turn(&self, turn: &Run) -> Result<bool, WorkError>;

    /// A turn by id (turns are not in [`run`](Self::run): the runs of tickets keep their own
    /// store and counts).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn turn(&self, id: &RunId) -> Result<Option<Run>, WorkError>;

    /// The turns of a conversation, oldest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn turns_of(&self, conversation: &ConversationId) -> Result<Vec<Run>, WorkError>;

    /// The turns in any of these states, oldest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn turns_in(&self, statuses: &[RunStatus]) -> Result<Vec<Run>, WorkError>;

    /// Writes a turn after a change, if its `rev` is still the stored one.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when it changed meanwhile; [`WorkError::NotFound`].
    async fn commit_turn(&self, turn: &Run) -> Result<(), WorkError>;

    /// Claims the oldest queued turn of `workspace`'s projects that the runtime can take: its
    /// provider is supported, it names no other runtime and its label is among the runtime's. The
    /// turn is claimed with a lease of `lease_ttl_ms` and sees the conversation's thread up to its
    /// last message. The project caps of tickets do not apply to a turn.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn claim_next_turn(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
        now: i64,
        lease_ttl_ms: i64,
    ) -> Result<Option<Run>, WorkError>;

    /// The runs of a ticket, oldest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn runs_of_ticket(&self, ticket: &TicketId) -> Result<Vec<Run>, WorkError>;

    /// The runs in any of these states.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn runs_in(&self, statuses: &[RunStatus]) -> Result<Vec<Run>, WorkError>;

    /// The claimed or running runs whose lease belongs to `runtime`.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn runs_leased_by(&self, runtime: &str) -> Result<Vec<Run>, WorkError>;

    /// Events of a run with `seq` above `after`, in order.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn events(&self, run: &RunId, after: u64, limit: u32)
    -> Result<Vec<RunEvent>, WorkError>;

    /// The highest `seq` stored for a run; 0 when it has none.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn last_event_seq(&self, run: &RunId) -> Result<u64, WorkError>;
}

/// The time, in Unix milliseconds.
pub trait Clock: Send + Sync {
    /// Now.
    fn now_ms(&self) -> i64;
}

/// Where ids come from (time-ordered, unique).
pub trait IdSource: Send + Sync {
    /// A new id.
    fn next_id(&self) -> String;
}

/// What happened, for whoever listens (the SSE of D130). A domain fact, never a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DomainEvent {
    /// A ticket was created.
    TicketCreated {
        /// Its key.
        ticket: TicketKey,
    },
    /// A ticket changed state.
    TicketStatusChanged {
        /// Its key.
        ticket: TicketKey,
        /// Where it was.
        from: TicketStatus,
        /// Where it is.
        to: TicketStatus,
    },
    /// A message joined a thread.
    MessageAdded {
        /// The ticket's key.
        ticket: TicketKey,
        /// The message's place in the thread.
        seq: u32,
    },
    /// A run entered the queue.
    RunQueued {
        /// The run.
        run: RunId,
        /// The ticket's key.
        ticket: TicketKey,
    },
    /// A run started.
    RunStarted {
        /// The run.
        run: RunId,
    },
    /// A run ended.
    RunFinished {
        /// The run.
        run: RunId,
        /// How.
        status: RunStatus,
    },
    /// A run reported a problem (or lost its runtime).
    ProblemReported {
        /// The run.
        run: RunId,
    },
    /// A runtime registered.
    RuntimeOnline {
        /// Its name.
        runtime: String,
        /// The workspace it belongs to.
        workspace: WorkspaceName,
    },
    /// A runtime left or was removed.
    RuntimeOffline {
        /// Its name.
        runtime: String,
        /// The workspace it belongs to.
        workspace: WorkspaceName,
    },
}

impl DomainEvent {
    /// The event's name on the wire (`ticket.created`, ...).
    #[must_use]
    pub fn name(&self) -> &'static str {
        match self {
            Self::TicketCreated { .. } => "ticket.created",
            Self::TicketStatusChanged { .. } => "ticket.status_changed",
            Self::MessageAdded { .. } => "message.added",
            Self::RunQueued { .. } => "run.queued",
            Self::RunStarted { .. } => "run.started",
            Self::RunFinished { .. } => "run.finished",
            Self::ProblemReported { .. } => "problem.reported",
            Self::RuntimeOnline { .. } => "runtime.online",
            Self::RuntimeOffline { .. } => "runtime.offline",
        }
    }
}

/// Where domain events go (never blocks, never fails: a lost event is a resync for the listener).
pub trait EventBus: Send + Sync {
    /// Announces a fact.
    fn publish(&self, event: DomainEvent);
}

/// An [`EventBus`] nobody listens to.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopEventBus;

impl EventBus for NoopEventBus {
    fn publish(&self, _event: DomainEvent) {}
}

/// The long-poll's wait: a claiming runtime sleeps until new work may exist, with a cap. The
/// adapter implements it with tokio; the core only says when to wake.
#[async_trait]
pub trait QueueWaker: Send + Sync {
    /// Work may be claimable now (a run was queued, or a slot freed).
    fn wake(&self);

    /// Waits until woken or `max_ms` passes, whichever comes first.
    async fn wait(&self, max_ms: u64);
}

/// A [`QueueWaker`] that wakes nobody and waits for nothing.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoopQueueWaker;

#[async_trait]
impl QueueWaker for NoopQueueWaker {
    fn wake(&self) {}

    async fn wait(&self, _max_ms: u64) {}
}

/// What the orchestrator adds to a turn besides the thread: the system prompt and the memory
/// pack. R4 fills it (own prompt, Brasa's pack); R1 hands an empty one.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PromptPack {
    /// The system prompt (base prompt plus the harness profile).
    pub system: String,
    /// The memory pack, marked as data (D64).
    pub memory: Option<String>,
    /// The profile's token limit (D103); the runtime stops the run at 120 % of it.
    pub max_tokens: Option<u64>,
    /// What is left of a conversation's token budget when its turn is claimed (T5.3): the
    /// runtime stops the turn once its input plus output tokens pass it, with no margin. None for
    /// the runs of tickets.
    pub budget_tokens: Option<u64>,
}

/// The seam where R4 assembles the prompt of a claimed run.
#[async_trait]
pub trait PromptSource: Send + Sync {
    /// The prompt pack for this turn of the ticket.
    ///
    /// # Errors
    /// [`WorkError`] when the pack cannot be built.
    async fn pack(
        &self,
        ticket: &Ticket,
        project: &Project,
        new_messages: &[Message],
    ) -> Result<PromptPack, WorkError>;

    /// The prompt pack when an agent runs the ticket (D138): what [`pack`](Self::pack) gives,
    /// plus the agent's own instructions and skills. A source that knows nothing of agents
    /// answers as `pack` does.
    ///
    /// # Errors
    /// [`WorkError`] when the pack cannot be built.
    async fn pack_for(
        &self,
        ticket: &Ticket,
        project: &Project,
        _agent: Option<&Agent>,
        new_messages: &[Message],
    ) -> Result<PromptPack, WorkError> {
        self.pack(ticket, project, new_messages).await
    }
}

/// A [`PromptSource`] with nothing to add: the pack is empty until R4 assembles the real one.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmptyPromptSource;

#[async_trait]
impl PromptSource for EmptyPromptSource {
    async fn pack(&self, _: &Ticket, _: &Project, _: &[Message]) -> Result<PromptPack, WorkError> {
        Ok(PromptPack::default())
    }
}

/// Serves the work tools of the agent (`get_ticket`, `deliver_result`, `report_problem`, `link_pr`,
/// the memory tools) for a run a runtime holds. R4 implements it; the HTTP adapter checks the
/// lease first and only then asks the host.
#[async_trait]
pub trait ToolHost: Send + Sync {
    /// Answers one tool call of the run. A failure of the tool is a reply with `is_error`.
    async fn call(&self, run: &Run, call: &ToolCall) -> ToolReply;
}

/// A [`ToolHost`] with no tools: every call is an error the agent can read.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoTools;

#[async_trait]
impl ToolHost for NoTools {
    async fn call(&self, _run: &Run, call: &ToolCall) -> ToolReply {
        ToolReply {
            content: format!(
                "{{\"error\":\"unknown tool {}\"}}",
                call.tool.escape_default()
            ),
            is_error: true,
        }
    }
}

/// Why the size of a pull request could not be read. The text is for the agent and the log: it
/// never carries the forge's own words.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct PullStatsError(pub String);

/// Reads what a pull request changes, to judge it against the `pr` guardrails before it is linked
/// (S8, T4.3). The adapter reads GitHub; nothing else in the core talks to a forge.
#[async_trait]
pub trait PullStats: Send + Sync {
    /// The lines and the files of the pull request at `url`.
    async fn change_of(&self, url: &str) -> Result<PullChange, PullStatsError>;
}

/// A [`PullStats`] that reads nothing: a run whose project sets `pr` rules cannot link a pull
/// request through it (the rules cannot be checked, so the link is refused).
#[derive(Debug, Clone, Copy, Default)]
pub struct NoPullStats;

#[async_trait]
impl PullStats for NoPullStats {
    async fn change_of(&self, _url: &str) -> Result<PullChange, PullStatsError> {
        Err(PullStatsError(
            "no GitHub access is configured to read pull requests".to_owned(),
        ))
    }
}

/// A [`PullStats`] with one fixed answer: what tests and the local wiring use when they know it.
#[derive(Debug, Clone)]
pub struct StaticPullStats(pub Result<PullChange, PullStatsError>);

#[async_trait]
impl PullStats for StaticPullStats {
    async fn change_of(&self, _url: &str) -> Result<PullChange, PullStatsError> {
        self.0.clone()
    }
}

/// Where the templates of agents come from (S12). Embedded in the binary by default; adding one
/// is a matter of adding a file to the catalog.
pub trait AgentTemplates: Send + Sync {
    /// The template of that name.
    fn template(&self, name: &str) -> Option<AgentTemplate>;

    /// Every template, sorted by name.
    fn templates(&self) -> Vec<AgentTemplate>;
}

/// An [`AgentTemplates`] with no templates: creating an agent from it is always refused.
#[derive(Debug, Clone, Copy, Default)]
pub struct NoAgentTemplates;

impl AgentTemplates for NoAgentTemplates {
    fn template(&self, _name: &str) -> Option<AgentTemplate> {
        None
    }

    fn templates(&self) -> Vec<AgentTemplate> {
        Vec::new()
    }
}
