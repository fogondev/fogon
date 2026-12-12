use std::collections::{HashMap, HashSet};

use super::agent::AgentName;
use super::error::DomainError;
use super::ids::{RunId, TicketId};
use super::project::DEFAULT_MAX_CONCURRENT_RUNS;
use super::run::{ClaimGrant, Run};
use super::ticket::{Ticket, TicketSession, TicketStatus};

/// What a runtime offers when it asks for work: its name, the slots it has free and what it declared
/// when it registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimRequest {
    /// The runtime's name.
    pub runtime: String,
    /// Runs it can take now; zero claims nothing.
    pub free_slots: u32,
    /// The providers it runs.
    pub providers: Vec<String>,
    /// Its labels.
    pub labels: Vec<String>,
    /// Whether it runs conversation turns (S9): an older runtime does not, and would run a turn as
    /// a ticket's work with the project's guard instead of the closed `talk` profile.
    pub talk: bool,
}

/// What the queue knows about the runs already active: how many per project and which tickets.
#[derive(Debug, Clone, Default)]
pub struct ClaimContext {
    max_by_project: HashMap<String, u32>,
    active_by_project: HashMap<String, u32>,
    active_tickets: HashSet<TicketId>,
    /// The tickets with an active run, one entry per run (for the agents' counts).
    active_runs: Vec<TicketId>,
    max_by_agent: HashMap<AgentName, u32>,
    agent_of_ticket: HashMap<TicketId, AgentName>,
}

impl ClaimContext {
    /// The limits of the projects (`max_concurrent_runs`) and the runs that are claimed or running.
    #[must_use]
    pub fn new(max_by_project: HashMap<String, u32>, active: &[Run]) -> Self {
        let mut active_by_project: HashMap<String, u32> = HashMap::new();
        let mut active_tickets = HashSet::new();
        let mut active_runs = Vec::new();
        for run in active.iter().filter(|run| run.status.is_active()) {
            *active_by_project.entry(run.project.clone()).or_default() += 1;
            active_tickets.insert(run.ticket.clone());
            active_runs.push(run.ticket.clone());
        }
        Self {
            max_by_project,
            active_by_project,
            active_tickets,
            active_runs,
            max_by_agent: HashMap::new(),
            agent_of_ticket: HashMap::new(),
        }
    }

    /// Adds the agents' caps (`max_parallel_runs`; an agent with no entry has none) and which agent
    /// each ticket belongs to. A run, queued or active, counts for the agent its ticket names *now*
    /// (or the project's default agent): a ticket reassigned while its run is active moves that run
    /// to the new agent's count from the next claim on. A run whose ticket is not in the map is
    /// counted for no agent and capped by none.
    #[must_use]
    pub fn with_agent_caps(
        mut self,
        max_by_agent: HashMap<AgentName, u32>,
        agent_of_ticket: HashMap<TicketId, AgentName>,
    ) -> Self {
        self.max_by_agent = max_by_agent;
        self.agent_of_ticket = agent_of_ticket;
        self
    }

    fn has_agent_room(&self, ticket: &TicketId) -> bool {
        let Some(agent) = self.agent_of_ticket.get(ticket) else {
            return true;
        };
        let Some(limit) = self.max_by_agent.get(agent) else {
            return true;
        };
        let active = self
            .active_runs
            .iter()
            .filter(|t| self.agent_of_ticket.get(*t) == Some(agent))
            .count();
        active < *limit as usize
    }

    fn has_room(&self, project: &str) -> bool {
        let limit = self
            .max_by_project
            .get(project)
            .copied()
            .unwrap_or(DEFAULT_MAX_CONCURRENT_RUNS);
        self.active_by_project.get(project).copied().unwrap_or(0) < limit
    }
}

fn eligible(request: &ClaimRequest, run: &Run, context: &ClaimContext) -> bool {
    run.status == super::run::RunStatus::Queued
        && request.providers.contains(&run.requirements.provider)
        && run
            .requirements
            .runtime
            .as_ref()
            .is_none_or(|name| *name == request.runtime)
        && run
            .requirements
            .label
            .as_ref()
            .is_none_or(|label| request.labels.contains(label))
        && context.has_room(&run.project)
        && context.has_agent_room(&run.ticket)
        && !context.active_tickets.contains(&run.ticket)
}

/// The claim policy: the oldest queued run (by `queued_at`, then id) that the runtime can take.
/// Its provider is supported, it names no other runtime, its label is among the runtime's, its
/// project has fewer active runs than `max_concurrent_runs` (default 1), and its ticket has no
/// active run, and its agent has fewer active runs than its `max_parallel_runs` (none: no cap).
/// `None` when nothing qualifies or the runtime has no free slot.
#[must_use]
pub fn plan(request: &ClaimRequest, queued: &[Run], context: &ClaimContext) -> Option<RunId> {
    if request.free_slots == 0 {
        return None;
    }
    queued
        .iter()
        .filter(|run| eligible(request, run, context))
        .min_by(|a, b| (a.queued_at, &a.id).cmp(&(b.queued_at, &b.id)))
        .map(|run| run.id.clone())
}

/// What the store adds when it applies a claim.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClaimStamp {
    /// Now, Unix milliseconds.
    pub now: i64,
    /// The lease's duration.
    pub ttl_ms: i64,
    /// The last message in the ticket's thread.
    pub messages_to: u32,
}

/// Applies a claim to the run and its ticket: the run is claimed with a lease, the ticket goes to
/// `in_progress` (it already is when the run is a retry or a follow-up), and the run resumes the ticket's session only when it lives on this runtime.
///
/// # Errors
/// [`DomainError`] when the run is not queued or the ticket is not `todo`; nothing is returned.
pub fn apply_claim(
    mut run: Run,
    mut ticket: Ticket,
    request: &ClaimRequest,
    stamp: ClaimStamp,
) -> Result<(Run, Ticket), DomainError> {
    let session_in = ticket
        .session
        .as_ref()
        .filter(|TicketSession { runtime, .. }| *runtime == request.runtime)
        .map(|session| session.id.clone());
    // A ticket whose run went back to the queue (or whose follow-up is queued) is still in progress.
    if ticket.status != TicketStatus::InProgress {
        ticket.transition(TicketStatus::InProgress, stamp.now)?;
    }
    run.claim(
        ClaimGrant {
            runtime: request.runtime.clone(),
            messages_to: stamp.messages_to,
            session_in,
        },
        stamp.now,
        stamp.ttl_ms,
    )?;
    Ok((run, ticket))
}

/// The agent a ticket's runs belong to: the one it names, else the project's default.
#[must_use]
pub fn agent_of(ticket: &Ticket, project_default: Option<&AgentName>) -> Option<AgentName> {
    ticket.agent.clone().or_else(|| project_default.cloned())
}
