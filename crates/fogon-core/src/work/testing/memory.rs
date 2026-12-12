use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Mutex;

use async_trait::async_trait;

use crate::work::application::{
    Changes, Claimed, Committed, ConversationFilter, NewTicket, NewWorkspaceTicket, TicketFilter,
    TriggerStore, WorkError, WorkStore,
};
use crate::work::domain::{
    Agent, AgentName, ClaimContext, ClaimGrant, ClaimRequest, ClaimStamp, Conversation,
    ConversationId, ConversationMessage, ConversationStatus, Creation, KeyPrefix,
    MAX_PENDING_PROPOSALS, Message, NewConversationMessage, Project, ProposalId, ProposalStatus,
    Run, RunEvent, RunId, RunStatus, Ticket, TicketId, TicketKey, TicketProposal, Trigger,
    TriggerName, Workspace, WorkspaceName, WorkspaceTicket, apply_claim, plan,
};

#[derive(Debug, Clone)]
struct State {
    workspaces: BTreeMap<WorkspaceName, Workspace>,
    agents: BTreeMap<(WorkspaceName, AgentName), Agent>,
    projects: BTreeMap<String, Project>,
    /// `(project, agent)` pairs: the agents assigned to each project.
    assignments: BTreeSet<(String, AgentName)>,
    tickets: BTreeMap<TicketId, Ticket>,
    next_number: HashMap<String, u32>,
    workspace_tickets: BTreeMap<TicketId, WorkspaceTicket>,
    workspace_next: HashMap<WorkspaceName, u32>,
    messages: Vec<Message>,
    runs: BTreeMap<RunId, Run>,
    events: BTreeMap<(RunId, u64), RunEvent>,
    conversations: BTreeMap<ConversationId, Conversation>,
    conversation_messages: Vec<ConversationMessage>,
    proposals: BTreeMap<ProposalId, TicketProposal>,
    turns: BTreeMap<RunId, Run>,
    triggers: BTreeMap<(WorkspaceName, TriggerName), Trigger>,
    webhook_secrets: BTreeMap<(WorkspaceName, TriggerName), String>,
    deliveries: BTreeMap<(WorkspaceName, TriggerName, String), TicketId>,
}

impl Default for State {
    /// An empty store, with the `default` workspace every store starts with.
    fn default() -> Self {
        let default = Workspace::new(WorkspaceName::default(), 0);
        Self {
            workspaces: BTreeMap::from([(default.name.clone(), default)]),
            agents: BTreeMap::new(),
            projects: BTreeMap::new(),
            assignments: BTreeSet::new(),
            tickets: BTreeMap::new(),
            next_number: HashMap::new(),
            workspace_tickets: BTreeMap::new(),
            workspace_next: HashMap::new(),
            messages: Vec::new(),
            runs: BTreeMap::new(),
            events: BTreeMap::new(),
            conversations: BTreeMap::new(),
            conversation_messages: Vec::new(),
            proposals: BTreeMap::new(),
            turns: BTreeMap::new(),
            triggers: BTreeMap::new(),
            webhook_secrets: BTreeMap::new(),
            deliveries: BTreeMap::new(),
        }
    }
}

/// The work store in memory: the double of every test, and what the conformance suite compares the
/// SQL stores against. One lock, so every step is atomic.
#[derive(Debug, Default)]
pub struct InMemoryWorkStore {
    state: Mutex<State>,
}

impl InMemoryWorkStore {
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, State>, WorkError> {
        self.state
            .lock()
            .map_err(|_| WorkError::Unavailable("the store lock is poisoned".to_owned()))
    }
}

fn conflict<T>(what: &str) -> Result<T, WorkError> {
    Err(WorkError::Conflict(what.to_owned()))
}

impl State {
    #[allow(clippy::too_many_lines)] // one step per kind of change, in order
    fn apply(&mut self, changes: Changes) -> Result<Committed, WorkError> {
        let mut committed = Committed::default();
        for new in changes.new_workspace_tickets {
            committed
                .workspace_tickets
                .push(self.open_workspace_ticket(new)?);
        }
        for new in changes.new_tickets {
            committed.tickets.push(self.open_ticket(new)?);
        }
        if let Some((run, most)) = &changes.created_by_run_at_most {
            let made = |creation: Option<&Creation>| creation.is_some_and(|c| &c.run == run);
            let total = self
                .tickets
                .values()
                .filter(|t| made(t.creation.as_ref()))
                .count()
                + self
                    .workspace_tickets
                    .values()
                    .filter(|t| made(t.creation.as_ref()))
                    .count();
            if total > *most as usize {
                return conflict("the run already created the most tickets it may");
            }
        }
        for mut ticket in changes.workspace_tickets {
            let stored = self
                .workspace_tickets
                .get(&ticket.id)
                .ok_or_else(|| not_found("ticket", ticket.id.as_str()))?;
            if stored.rev != ticket.rev {
                return conflict("the ticket changed since it was read");
            }
            ticket.rev += 1;
            self.workspace_tickets.insert(ticket.id.clone(), ticket);
        }
        for new in changes.new_messages {
            if let Some(submission) = &new.submission_id {
                let project = self.tickets.get(&new.ticket).map(|t| t.project.clone());
                if self.messages.iter().any(|m| {
                    m.submission_id.as_ref() == Some(submission)
                        && self.tickets.get(&m.ticket).map(|t| &t.project) == project.as_ref()
                }) {
                    return conflict("the submission id is already posted");
                }
            }
            if !self.tickets.contains_key(&new.ticket) {
                return Err(not_found("ticket", new.ticket.as_str()));
            }
            let seq = thread_len(&self.messages, &new.ticket) + 1;
            let message = new.numbered(seq);
            self.messages.push(message.clone());
            committed.messages.push(message);
        }
        for run in changes.new_runs {
            if self.runs.contains_key(&run.id) {
                return conflict("the run already exists");
            }
            if !self.tickets.contains_key(&run.ticket) {
                return Err(not_found("ticket", run.ticket.as_str()));
            }
            self.runs.insert(run.id.clone(), run);
        }
        for mut ticket in changes.tickets {
            let stored = self
                .tickets
                .get(&ticket.id)
                .ok_or_else(|| not_found("ticket", ticket.id.as_str()))?;
            if stored.rev != ticket.rev {
                return conflict("the ticket changed since it was read");
            }
            ticket.rev += 1;
            self.tickets.insert(ticket.id.clone(), ticket);
        }
        for mut run in changes.runs {
            let stored = self
                .runs
                .get(&run.id)
                .ok_or_else(|| not_found("run", run.id.as_str()))?;
            if stored.rev != run.rev {
                return conflict("the run changed since it was read");
            }
            run.rev += 1;
            self.runs.insert(run.id.clone(), run);
        }
        for event in changes.events {
            if !self.runs.contains_key(&event.run) {
                return Err(not_found("run", event.run.as_str()));
            }
            let key = (event.run.clone(), event.seq);
            if self.events.contains_key(&key) {
                return conflict("the event seq is already stored");
            }
            self.events.insert(key, event);
        }
        for decision in changes.proposal_decisions {
            let proposal = self
                .proposals
                .get_mut(&decision.id)
                .ok_or_else(|| not_found("proposal", decision.id.as_str()))?;
            if proposal.status != ProposalStatus::Pending {
                return conflict("the proposal was already decided");
            }
            proposal.status = decision.status;
            proposal.tickets = decision.tickets;
            proposal.decided_at = Some(decision.at);
        }
        for link in changes.parents {
            self.link_parent(&link.child, &link.parent)?;
        }
        for delivery in changes.trigger_deliveries {
            let key = (delivery.workspace, delivery.trigger, delivery.delivery);
            if self.deliveries.contains_key(&key) {
                return conflict("the delivery already made a ticket");
            }
            self.deliveries.insert(key, delivery.ticket);
        }
        for ticket in &mut committed.tickets {
            if let Some(linked) = self.tickets.get(&ticket.id) {
                ticket.parent.clone_from(&linked.parent);
            }
        }
        Ok(committed)
    }

    fn open_workspace_ticket(
        &mut self,
        new: NewWorkspaceTicket,
    ) -> Result<WorkspaceTicket, WorkError> {
        let prefix = self
            .workspaces
            .get(&new.workspace)
            .ok_or_else(|| not_found("workspace", new.workspace.as_str()))?
            .key_prefix
            .clone()
            .ok_or_else(|| {
                WorkError::Conflict(format!(
                    "the workspace {} has no ticket key prefix: set one first",
                    new.workspace
                ))
            })?;
        let counter = self
            .workspace_next
            .entry(new.workspace.clone())
            .or_insert(0);
        *counter += 1;
        let key = TicketKey::new(prefix, *counter)?;
        let mut ticket =
            WorkspaceTicket::open(new.id, new.workspace, key, &new.draft, new.created_at);
        ticket.conversation = new.conversation;
        ticket.creation = new.creation;
        self.workspace_tickets
            .insert(ticket.id.clone(), ticket.clone());
        Ok(ticket)
    }

    fn link_parent(&mut self, child: &TicketId, parent: &TicketId) -> Result<(), WorkError> {
        let parent = self
            .workspace_tickets
            .get(parent)
            .ok_or_else(|| not_found("ticket", parent.as_str()))?
            .clone();
        let child = self
            .tickets
            .get(child)
            .ok_or_else(|| not_found("ticket", child.as_str()))?;
        let in_workspace = self
            .projects
            .get(&child.project)
            .is_some_and(|p| p.workspace == parent.workspace);
        if !in_workspace {
            return Err(not_found("ticket", parent.key.to_string().as_str()));
        }
        if child.parent.is_some() {
            return conflict("the ticket already has a parent");
        }
        let id = child.id.clone();
        if let Some(stored) = self.tickets.get_mut(&id) {
            stored.parent = Some(parent.key);
        }
        Ok(())
    }

    fn open_ticket(&mut self, new: NewTicket) -> Result<Ticket, WorkError> {
        let project = self
            .projects
            .get(&new.project)
            .ok_or_else(|| not_found("project", &new.project))?;
        let counter = self.next_number.entry(new.project.clone()).or_insert(0);
        *counter += 1;
        let key = TicketKey::new(project.key_prefix.clone(), *counter)?;
        let mut ticket = Ticket::open(new.id, new.project, key, new.draft, new.created_at);
        ticket.agent = new.agent;
        ticket.conversation = new.conversation;
        ticket.creation = new.creation;
        self.tickets.insert(ticket.id.clone(), ticket.clone());
        Ok(ticket)
    }
}

fn thread_len(messages: &[Message], ticket: &TicketId) -> u32 {
    let count = messages.iter().filter(|m| m.ticket == *ticket).count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

fn not_found(kind: &'static str, id: &str) -> WorkError {
    WorkError::NotFound {
        kind,
        id: crate::shared::domain::quote(id),
    }
}

#[async_trait]
impl WorkStore for InMemoryWorkStore {
    async fn put_workspace(&self, workspace: &Workspace) -> Result<(), WorkError> {
        self.lock()?
            .workspaces
            .entry(workspace.name.clone())
            .or_insert_with(|| workspace.clone().with_key_prefix(None));
        Ok(())
    }

    async fn set_workspace_key_prefix(
        &self,
        name: &WorkspaceName,
        prefix: Option<&KeyPrefix>,
    ) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let Some(current) = state.workspaces.get(name) else {
            return Err(not_found("workspace", name.as_str()));
        };
        if current.key_prefix.as_ref() == prefix {
            return Ok(());
        }
        if let Some(prefix) = prefix
            && (state.projects.values().any(|p| p.key_prefix == *prefix)
                || state
                    .workspaces
                    .values()
                    .any(|w| w.name != *name && w.key_prefix.as_ref() == Some(prefix)))
        {
            return conflict("another workspace or a project has this key prefix");
        }
        if state
            .workspace_tickets
            .values()
            .any(|t| t.workspace == *name)
        {
            return conflict("the key prefix of a workspace with tickets cannot change");
        }
        if let Some(workspace) = state.workspaces.get_mut(name) {
            workspace.key_prefix = prefix.cloned();
        }
        Ok(())
    }

    async fn workspace_ticket(&self, id: &TicketId) -> Result<Option<WorkspaceTicket>, WorkError> {
        Ok(self.lock()?.workspace_tickets.get(id).cloned())
    }

    async fn workspace_ticket_by_key(
        &self,
        key: &TicketKey,
    ) -> Result<Option<WorkspaceTicket>, WorkError> {
        Ok(self
            .lock()?
            .workspace_tickets
            .values()
            .find(|t| t.key == *key)
            .cloned())
    }

    async fn workspace_tickets(
        &self,
        workspace: &WorkspaceName,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicket>, WorkError> {
        let mut found: Vec<WorkspaceTicket> = self
            .lock()?
            .workspace_tickets
            .values()
            .filter(|t| t.workspace == *workspace)
            .cloned()
            .collect();
        found.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn children_of(&self, parent: &TicketKey) -> Result<Vec<Ticket>, WorkError> {
        let mut found: Vec<Ticket> = self
            .lock()?
            .tickets
            .values()
            .filter(|t| t.parent.as_ref() == Some(parent))
            .cloned()
            .collect();
        found.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        Ok(found)
    }

    async fn tickets_created_by_run(&self, run: &RunId) -> Result<u32, WorkError> {
        let state = self.lock()?;
        let made = |creation: Option<&Creation>| creation.is_some_and(|c| &c.run == run);
        let count = state
            .tickets
            .values()
            .filter(|t| made(t.creation.as_ref()))
            .count()
            + state
                .workspace_tickets
                .values()
                .filter(|t| made(t.creation.as_ref()))
                .count();
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    async fn workspace(&self, name: &WorkspaceName) -> Result<Option<Workspace>, WorkError> {
        Ok(self.lock()?.workspaces.get(name).cloned())
    }

    async fn workspaces(&self) -> Result<Vec<Workspace>, WorkError> {
        Ok(self.lock()?.workspaces.values().cloned().collect())
    }

    async fn put_agent(&self, agent: &Agent) -> Result<(), WorkError> {
        agent.validate()?;
        let mut state = self.lock()?;
        if !state.workspaces.contains_key(&agent.workspace) {
            return Err(not_found("workspace", agent.workspace.as_str()));
        }
        let mut stored = agent.clone();
        if let Some(old) = state
            .agents
            .get(&(agent.workspace.clone(), agent.name.clone()))
        {
            stored.template.clone_from(&old.template);
            stored.created_at = old.created_at;
        }
        state
            .agents
            .insert((agent.workspace.clone(), agent.name.clone()), stored);
        Ok(())
    }

    async fn agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<Option<Agent>, WorkError> {
        Ok(self
            .lock()?
            .agents
            .get(&(workspace.clone(), name.clone()))
            .cloned())
    }

    async fn agents(&self, workspace: &WorkspaceName) -> Result<Vec<Agent>, WorkError> {
        Ok(self
            .lock()?
            .agents
            .values()
            .filter(|agent| agent.workspace == *workspace)
            .cloned()
            .collect())
    }

    async fn delete_agent(
        &self,
        workspace: &WorkspaceName,
        name: &AgentName,
    ) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let key = (workspace.clone(), name.clone());
        if !state.agents.contains_key(&key) {
            return Err(not_found("agent", name.as_str()));
        }
        if state
            .projects
            .values()
            .any(|p| p.workspace == *workspace && p.default_agent.as_ref() == Some(name))
        {
            return conflict("a project has this agent as its default");
        }
        state.agents.remove(&key);
        let projects: Vec<String> = state
            .projects
            .values()
            .filter(|p| p.workspace == *workspace)
            .map(|p| p.name.clone())
            .collect();
        state
            .assignments
            .retain(|(project, agent)| !(agent == name && projects.contains(project)));
        for ticket in state.tickets.values_mut() {
            if ticket.agent.as_ref() == Some(name) && projects.contains(&ticket.project) {
                ticket.agent = None;
                ticket.rev += 1;
            }
        }
        Ok(())
    }

    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let workspace = state
            .projects
            .get(project)
            .ok_or_else(|| not_found("project", project))?
            .workspace
            .clone();
        if !state.agents.contains_key(&(workspace, agent.clone())) {
            return Err(not_found("agent", agent.as_str()));
        }
        state
            .assignments
            .insert((project.to_owned(), agent.clone()));
        Ok(())
    }

    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let stored = state
            .projects
            .get(project)
            .ok_or_else(|| not_found("project", project))?;
        if stored.default_agent.as_ref() == Some(agent) {
            return conflict("the default agent of a project stays assigned to it");
        }
        if !state
            .assignments
            .remove(&(project.to_owned(), agent.clone()))
        {
            return Err(not_found("assignment", agent.as_str()));
        }
        Ok(())
    }

    async fn agents_of_project(&self, project: &str) -> Result<Vec<AgentName>, WorkError> {
        Ok(self
            .lock()?
            .assignments
            .iter()
            .filter(|(name, _)| name == project)
            .map(|(_, agent)| agent.clone())
            .collect())
    }

    async fn projects_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<Vec<String>, WorkError> {
        let state = self.lock()?;
        Ok(state
            .assignments
            .iter()
            .filter(|(project, name)| {
                name == agent
                    && state
                        .projects
                        .get(project)
                        .is_some_and(|p| p.workspace == *workspace)
            })
            .map(|(project, _)| project.clone())
            .collect())
    }

    async fn put_project(&self, project: &Project) -> Result<(), WorkError> {
        project.validate()?;
        let mut state = self.lock()?;
        if !state.workspaces.contains_key(&project.workspace) {
            return Err(not_found("workspace", project.workspace.as_str()));
        }
        if let Some(agent) = &project.default_agent
            && !state
                .agents
                .contains_key(&(project.workspace.clone(), agent.clone()))
        {
            return Err(not_found("agent", agent.as_str()));
        }
        if state
            .projects
            .get(&project.name)
            .is_some_and(|old| old.workspace != project.workspace)
        {
            return conflict("the project name is taken by a project of another workspace");
        }
        if state
            .projects
            .values()
            .any(|p| p.name != project.name && p.key_prefix == project.key_prefix)
        {
            return conflict("another project has this key prefix");
        }
        if state
            .workspaces
            .values()
            .any(|w| w.key_prefix.as_ref() == Some(&project.key_prefix))
        {
            return conflict("a workspace has this key prefix");
        }
        if let Some(old) = state.projects.get(&project.name)
            && old.key_prefix != project.key_prefix
            && state.tickets.values().any(|t| t.project == project.name)
        {
            return conflict("the key prefix of a project with tickets cannot change");
        }
        if let Some(agent) = &project.default_agent {
            state
                .assignments
                .insert((project.name.clone(), agent.clone()));
        }
        state.projects.insert(project.name.clone(), project.clone());
        Ok(())
    }

    async fn project(&self, name: &str) -> Result<Option<Project>, WorkError> {
        Ok(self.lock()?.projects.get(name).cloned())
    }

    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        Ok(self.lock()?.projects.values().cloned().collect())
    }

    async fn commit(&self, changes: Changes) -> Result<Committed, WorkError> {
        let mut state = self.lock()?;
        let mut next = state.clone();
        let committed = next.apply(changes)?;
        *state = next;
        Ok(committed)
    }

    async fn claim_next(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
        now: i64,
        lease_ttl_ms: i64,
    ) -> Result<Option<Claimed>, WorkError> {
        let mut state = self.lock()?;
        let queued: Vec<Run> = state
            .runs
            .values()
            .filter(|r| r.status == RunStatus::Queued)
            .filter(|r| {
                state
                    .projects
                    .get(&r.project)
                    .is_some_and(|p| p.workspace == *workspace)
            })
            .cloned()
            .collect();
        let active: Vec<Run> = state
            .runs
            .values()
            .filter(|r| r.status.is_active())
            .cloned()
            .collect();
        let limits = state
            .projects
            .values()
            .map(|p| (p.name.clone(), p.max_concurrent_runs))
            .collect();
        // The agents' caps of this workspace; a run counts for the agent it was queued for.
        let caps: HashMap<AgentName, u32> = state
            .agents
            .values()
            .filter(|a| a.workspace == *workspace)
            .filter_map(|a| a.max_parallel_runs.map(|cap| (a.name.clone(), cap)))
            .collect();
        let context = ClaimContext::new(limits, &active).with_agent_caps(caps);
        let mut queued = queued;
        // A run whose ticket cannot take the claim is skipped: it never blocks the others.
        let (mut run, mut ticket) = loop {
            let Some(id) = plan(request, &queued, &context) else {
                return Ok(None);
            };
            let run = state
                .runs
                .get(&id)
                .cloned()
                .ok_or_else(|| not_found("run", id.as_str()))?;
            let ticket = state
                .tickets
                .get(&run.ticket)
                .cloned()
                .ok_or_else(|| not_found("ticket", run.ticket.as_str()))?;
            let stamp = ClaimStamp {
                now,
                ttl_ms: lease_ttl_ms,
                messages_to: thread_len(&state.messages, &ticket.id),
            };
            if let Ok(claimed) = apply_claim(run, ticket, request, stamp) {
                break claimed;
            }
            queued.retain(|r| r.id != id);
        };
        run.rev += 1;
        ticket.rev += 1;
        state.runs.insert(run.id.clone(), run.clone());
        state.tickets.insert(ticket.id.clone(), ticket.clone());
        Ok(Some(Claimed { run, ticket }))
    }

    async fn ticket(&self, id: &TicketId) -> Result<Option<Ticket>, WorkError> {
        Ok(self.lock()?.tickets.get(id).cloned())
    }

    async fn ticket_by_key(&self, key: &TicketKey) -> Result<Option<Ticket>, WorkError> {
        Ok(self
            .lock()?
            .tickets
            .values()
            .find(|t| t.key == *key)
            .cloned())
    }

    async fn tickets(&self, filter: &TicketFilter, limit: u32) -> Result<Vec<Ticket>, WorkError> {
        let state = self.lock()?;
        let mut found: Vec<Ticket> = state
            .tickets
            .values()
            .filter(|t| filter.project.as_ref().is_none_or(|p| *p == t.project))
            .filter(|t| filter.status.is_none_or(|s| s == t.status))
            .cloned()
            .collect();
        found.sort_by(|a, b| (b.created_at, &b.id).cmp(&(a.created_at, &a.id)));
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn messages(
        &self,
        ticket: &TicketId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError> {
        let state = self.lock()?;
        let mut found: Vec<Message> = state
            .messages
            .iter()
            .filter(|m| m.ticket == *ticket && m.seq > after)
            .cloned()
            .collect();
        found.sort_by_key(|m| m.seq);
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn message_by_submission(
        &self,
        project: &str,
        submission_id: &str,
    ) -> Result<Option<Message>, WorkError> {
        let state = self.lock()?;
        Ok(state
            .messages
            .iter()
            .find(|m| {
                m.submission_id.as_deref() == Some(submission_id)
                    && state
                        .tickets
                        .get(&m.ticket)
                        .is_some_and(|t| t.project == project)
            })
            .cloned())
    }

    async fn open_conversation(&self, conversation: &Conversation) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        if !state.workspaces.contains_key(&conversation.workspace) {
            return Err(not_found("workspace", conversation.workspace.as_str()));
        }
        if !state
            .agents
            .contains_key(&(conversation.workspace.clone(), conversation.agent.clone()))
        {
            return Err(not_found("agent", conversation.agent.as_str()));
        }
        if let Some(name) = &conversation.project {
            match state.projects.get(name) {
                Some(project) if project.workspace == conversation.workspace => {}
                _ => return Err(not_found("project", name)),
            }
        }
        if state.conversations.contains_key(&conversation.id) {
            return conflict("the conversation already exists");
        }
        state
            .conversations
            .insert(conversation.id.clone(), conversation.clone());
        Ok(())
    }

    async fn conversation(&self, id: &ConversationId) -> Result<Option<Conversation>, WorkError> {
        Ok(self.lock()?.conversations.get(id).cloned())
    }

    async fn conversations(
        &self,
        workspace: &WorkspaceName,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError> {
        let state = self.lock()?;
        let mut found: Vec<Conversation> = state
            .conversations
            .values()
            .filter(|c| c.workspace == *workspace)
            .filter(|c| filter.agent.as_ref().is_none_or(|a| c.agent == *a))
            .filter(|c| {
                filter
                    .project
                    .as_ref()
                    .is_none_or(|p| c.project.as_ref() == Some(p))
            })
            .cloned()
            .collect();
        found.sort_by(|a, b| {
            b.updated_at
                .cmp(&a.updated_at)
                .then_with(|| a.id.cmp(&b.id))
        });
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn append_conversation_message(
        &self,
        message: NewConversationMessage,
    ) -> Result<ConversationMessage, WorkError> {
        let mut state = self.lock()?;
        let conversation = state
            .conversations
            .get_mut(&message.conversation)
            .ok_or_else(|| not_found("conversation", message.conversation.as_str()))?;
        if conversation.status == ConversationStatus::Closed {
            return conflict("the conversation is closed");
        }
        conversation.updated_at = conversation.updated_at.max(message.at);
        let count = state
            .conversation_messages
            .iter()
            .filter(|m| m.conversation == message.conversation)
            .count();
        let stored = message.numbered(u32::try_from(count).unwrap_or(u32::MAX) + 1);
        state.conversation_messages.push(stored.clone());
        Ok(stored)
    }

    async fn conversation_messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError> {
        let state = self.lock()?;
        let mut found: Vec<ConversationMessage> = state
            .conversation_messages
            .iter()
            .filter(|m| m.conversation == *id && m.seq > after)
            .cloned()
            .collect();
        found.sort_by_key(|m| m.seq);
        found.truncate(limit as usize);
        Ok(found)
    }

    async fn set_conversation_session(
        &self,
        id: &ConversationId,
        session: &str,
        now: i64,
    ) -> Result<Conversation, WorkError> {
        let mut state = self.lock()?;
        let conversation = state
            .conversations
            .get_mut(id)
            .ok_or_else(|| not_found("conversation", id.as_str()))?;
        if conversation.status == ConversationStatus::Closed {
            return conflict("the conversation is closed");
        }
        conversation.provider_session = Some(session.to_owned());
        conversation.updated_at = conversation.updated_at.max(now);
        Ok(conversation.clone())
    }

    async fn close_conversation(
        &self,
        id: &ConversationId,
        now: i64,
    ) -> Result<Conversation, WorkError> {
        let mut state = self.lock()?;
        let conversation = state
            .conversations
            .get_mut(id)
            .ok_or_else(|| not_found("conversation", id.as_str()))?;
        if conversation.status == ConversationStatus::Open {
            conversation.status = ConversationStatus::Closed;
            conversation.updated_at = conversation.updated_at.max(now);
        }
        Ok(conversation.clone())
    }

    async fn run(&self, id: &RunId) -> Result<Option<Run>, WorkError> {
        Ok(self.lock()?.runs.get(id).cloned())
    }

    async fn queue_turn(&self, turn: &Run) -> Result<bool, WorkError> {
        let mut state = self.lock()?;
        let Some(conversation) = &turn.conversation else {
            return conflict("a turn names its conversation");
        };
        if !state.conversations.contains_key(conversation) {
            return Err(not_found("conversation", conversation.as_str()));
        }
        let active = state.turns.values().any(|t| {
            t.conversation.as_ref() == Some(conversation)
                && matches!(
                    t.status,
                    RunStatus::Queued | RunStatus::Claimed | RunStatus::Running
                )
        });
        if active {
            return Ok(false);
        }
        if state.turns.contains_key(&turn.id) {
            return conflict("the turn already exists");
        }
        state.turns.insert(turn.id.clone(), turn.clone());
        Ok(true)
    }

    async fn turn(&self, id: &RunId) -> Result<Option<Run>, WorkError> {
        Ok(self.lock()?.turns.get(id).cloned())
    }

    async fn close_conversations_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
        now: i64,
    ) -> Result<Vec<ConversationId>, WorkError> {
        let mut state = self.lock()?;
        let mut closed = Vec::new();
        for conversation in state
            .conversations
            .values_mut()
            .filter(|c| c.workspace == *workspace && c.agent == *agent && !c.agent_deleted)
        {
            if conversation.status == ConversationStatus::Open {
                conversation.status = ConversationStatus::Closed;
                conversation.updated_at = conversation.updated_at.max(now);
                closed.push(conversation.id.clone());
            }
            conversation.agent_deleted = true;
        }
        Ok(closed)
    }

    async fn add_proposal(&self, proposal: &TicketProposal) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let conversation = state
            .conversations
            .get(&proposal.conversation)
            .ok_or_else(|| not_found("conversation", proposal.conversation.as_str()))?;
        if conversation.status == ConversationStatus::Closed {
            return conflict("the conversation is closed");
        }
        if state.proposals.contains_key(&proposal.id) {
            return conflict("the proposal already exists");
        }
        let pending = state
            .proposals
            .values()
            .filter(|p| p.conversation == proposal.conversation)
            .filter(|p| p.status == ProposalStatus::Pending)
            .count();
        if pending >= MAX_PENDING_PROPOSALS {
            return conflict("the conversation has too many proposals waiting for a person");
        }
        state
            .proposals
            .insert(proposal.id.clone(), proposal.clone());
        Ok(())
    }

    async fn proposals_of(
        &self,
        conversation: &ConversationId,
    ) -> Result<Vec<TicketProposal>, WorkError> {
        let state = self.lock()?;
        let mut found: Vec<TicketProposal> = state
            .proposals
            .values()
            .filter(|p| p.conversation == *conversation)
            .cloned()
            .collect();
        found.sort_by(|a, b| (a.created_at, &a.id).cmp(&(b.created_at, &b.id)));
        Ok(found)
    }

    async fn proposal(&self, id: &ProposalId) -> Result<Option<TicketProposal>, WorkError> {
        Ok(self.lock()?.proposals.get(id).cloned())
    }

    async fn turns_of(&self, conversation: &ConversationId) -> Result<Vec<Run>, WorkError> {
        let state = self.lock()?;
        let mut turns: Vec<Run> = state
            .turns
            .values()
            .filter(|t| t.conversation.as_ref() == Some(conversation))
            .cloned()
            .collect();
        turns.sort_by(|a, b| (a.queued_at, &a.id).cmp(&(b.queued_at, &b.id)));
        Ok(turns)
    }

    async fn turns_in(&self, statuses: &[RunStatus]) -> Result<Vec<Run>, WorkError> {
        let state = self.lock()?;
        let mut turns: Vec<Run> = state
            .turns
            .values()
            .filter(|t| statuses.contains(&t.status))
            .cloned()
            .collect();
        turns.sort_by(|a, b| (a.queued_at, &a.id).cmp(&(b.queued_at, &b.id)));
        Ok(turns)
    }

    async fn commit_turn(&self, turn: &Run) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let stored = state
            .turns
            .get(&turn.id)
            .ok_or_else(|| not_found("turn", turn.id.as_str()))?;
        if stored.rev != turn.rev {
            return conflict("the turn changed since it was read");
        }
        let mut next = turn.clone();
        next.rev += 1;
        state.turns.insert(next.id.clone(), next);
        Ok(())
    }

    async fn claim_next_turn(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
        now: i64,
        lease_ttl_ms: i64,
    ) -> Result<Option<Run>, WorkError> {
        if request.free_slots == 0 {
            return Ok(None);
        }
        let mut state = self.lock()?;
        let inside = |project: &str| {
            state
                .projects
                .get(project)
                .is_some_and(|p| p.workspace == *workspace)
        };
        let next = state
            .turns
            .values()
            .filter(|t| {
                t.status == RunStatus::Queued
                    && inside(&t.project)
                    && request.providers.contains(&t.requirements.provider)
                    && t.requirements
                        .runtime
                        .as_ref()
                        .is_none_or(|name| *name == request.runtime)
                    && t.requirements
                        .label
                        .as_ref()
                        .is_none_or(|label| request.labels.contains(label))
            })
            .min_by(|a, b| (a.queued_at, &a.id).cmp(&(b.queued_at, &b.id)))
            .map(|t| t.id.clone());
        let Some(id) = next else {
            return Ok(None);
        };
        let Some(mut turn) = state.turns.get(&id).cloned() else {
            return Ok(None);
        };
        let thread = state
            .conversation_messages
            .iter()
            .filter(|m| turn.conversation.as_ref() == Some(&m.conversation))
            .map(|m| m.seq)
            .max()
            .unwrap_or(0);
        let session = turn
            .conversation
            .as_ref()
            .and_then(|c| state.conversations.get(c))
            .and_then(|c| c.provider_session.clone());
        turn.claim(
            ClaimGrant {
                runtime: request.runtime.clone(),
                messages_to: thread,
                session_in: session,
            },
            now,
            lease_ttl_ms,
        )?;
        turn.rev += 1;
        state.turns.insert(turn.id.clone(), turn.clone());
        Ok(Some(turn))
    }

    async fn runs_of_ticket(&self, ticket: &TicketId) -> Result<Vec<Run>, WorkError> {
        let state = self.lock()?;
        let mut runs: Vec<Run> = state
            .runs
            .values()
            .filter(|r| r.ticket == *ticket)
            .cloned()
            .collect();
        runs.sort_by(|a, b| (a.queued_at, &a.id).cmp(&(b.queued_at, &b.id)));
        Ok(runs)
    }

    async fn runs_in(&self, statuses: &[RunStatus]) -> Result<Vec<Run>, WorkError> {
        let state = self.lock()?;
        Ok(state
            .runs
            .values()
            .filter(|r| statuses.contains(&r.status))
            .cloned()
            .collect())
    }

    async fn runs_leased_by(&self, runtime: &str) -> Result<Vec<Run>, WorkError> {
        let state = self.lock()?;
        Ok(state
            .runs
            .values()
            .filter(|r| {
                r.status.is_active() && r.lease.as_ref().is_some_and(|l| l.runtime == runtime)
            })
            .cloned()
            .collect())
    }

    async fn events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError> {
        let state = self.lock()?;
        Ok(state
            .events
            .range((run.clone(), after + 1)..=(run.clone(), u64::MAX))
            .map(|(_, event)| event.clone())
            .take(limit as usize)
            .collect())
    }

    async fn last_event_seq(&self, run: &RunId) -> Result<u64, WorkError> {
        let state = self.lock()?;
        Ok(state
            .events
            .range((run.clone(), 0)..=(run.clone(), u64::MAX))
            .next_back()
            .map_or(0, |((_, seq), _)| *seq))
    }
}

#[async_trait]
impl TriggerStore for InMemoryWorkStore {
    async fn put_trigger(&self, trigger: &Trigger) -> Result<(), WorkError> {
        self.lock()?.triggers.insert(
            (trigger.workspace.clone(), trigger.name.clone()),
            trigger.clone(),
        );
        Ok(())
    }

    async fn trigger(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<Trigger>, WorkError> {
        Ok(self
            .lock()?
            .triggers
            .get(&(workspace.clone(), name.clone()))
            .cloned())
    }

    async fn triggers(&self, workspace: &WorkspaceName) -> Result<Vec<Trigger>, WorkError> {
        Ok(self
            .lock()?
            .triggers
            .values()
            .filter(|t| t.workspace == *workspace)
            .cloned()
            .collect())
    }

    async fn delete_trigger(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<bool, WorkError> {
        let mut state = self.lock()?;
        let key = (workspace.clone(), name.clone());
        state.webhook_secrets.remove(&key);
        state
            .deliveries
            .retain(|(w, t, _), _| !(w == workspace && t == name));
        Ok(state.triggers.remove(&key).is_some())
    }

    async fn delete_triggers_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<u64, WorkError> {
        let mut state = self.lock()?;
        let names: Vec<TriggerName> = state
            .triggers
            .values()
            .filter(|t| t.workspace == *workspace && t.agent == *agent)
            .map(|t| t.name.clone())
            .collect();
        for name in &names {
            let key = (workspace.clone(), name.clone());
            state.triggers.remove(&key);
            state.webhook_secrets.remove(&key);
        }
        Ok(names.len() as u64)
    }

    async fn put_webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        secret: &str,
    ) -> Result<(), WorkError> {
        let mut state = self.lock()?;
        let key = (workspace.clone(), name.clone());
        if !state.triggers.contains_key(&key) {
            return Err(not_found("trigger", name.as_str()));
        }
        state.webhook_secrets.insert(key, secret.to_owned());
        Ok(())
    }

    async fn webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<String>, WorkError> {
        Ok(self
            .lock()?
            .webhook_secrets
            .get(&(workspace.clone(), name.clone()))
            .cloned())
    }

    async fn delivered(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        delivery: &str,
    ) -> Result<Option<TicketId>, WorkError> {
        Ok(self
            .lock()?
            .deliveries
            .get(&(workspace.clone(), name.clone(), delivery.to_owned()))
            .cloned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_in_memory_store_passes_the_conformance_suite() {
        crate::work::testing::block_on(crate::work::testing::conformance::run_all(|| async {
            InMemoryWorkStore::default()
        }));
    }
}
