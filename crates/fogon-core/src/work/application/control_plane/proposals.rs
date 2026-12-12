//! Ticket proposals (S9, T5.4, D145): how a conversation turns into work. The agent proposes with
//! the `propose_ticket` tool (a talk tool: it stores a proposal and changes nothing else); a
//! person confirms or rejects it in the app. Confirming creates the ticket(s) and queues a normal
//! work run in the same atomic step, so no ticket exists without a human confirmation and no
//! proposal makes two sets of tickets. The run reads the ticket only: the conversation's
//! transcript and session are not given to it.

use super::{ControlPlane, WorkError};
use crate::work::application::ports::{
    Changes, DomainEvent, NewTicket, NewWorkspaceTicket, ParentLink, ProposalDecision,
};
use crate::work::domain::{
    ConversationId, ConversationStatus, DomainError, Origin, ProposalId, ProposalStatus,
    ProposedChild, ProposedTicket, Run, RunId, Ticket, TicketDraft, TicketId, TicketKey,
    TicketProposal, TicketStatus, WorkspaceName,
};

/// What the agent proposes (the arguments of `propose_ticket`, checked by [`ControlPlane::propose_ticket`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposeTicket {
    /// The ticket's title.
    pub title: String,
    /// What to do and why.
    pub description: String,
    /// How a person will know it is done.
    pub acceptance_criteria: Vec<String>,
    /// Tickets for other projects; only the agent of a whole workspace may send any.
    pub children: Vec<ProposeChild>,
}

/// A child of a proposal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposeChild {
    /// The project it is for.
    pub project: String,
    /// The title.
    pub title: String,
    /// What to do and why.
    pub description: String,
    /// How a person will know it is done.
    pub acceptance_criteria: Vec<String>,
}

/// A proposal with the tickets its confirmation made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProposalView {
    /// The proposal.
    pub proposal: TicketProposal,
    /// Its tickets, in order; empty until it is confirmed.
    pub tickets: Vec<Ticket>,
    /// The workspace ticket a confirmation of a whole-workspace proposal made as the parent of
    /// its tickets (S5, T7.1); none for a proposal of a project and until it is confirmed.
    pub parent: Option<TicketKey>,
}

fn not_found(kind: &'static str, id: &str) -> WorkError {
    WorkError::NotFound {
        kind,
        id: id.to_owned(),
    }
}

impl ControlPlane {
    /// Stores a proposal of an open conversation: no ticket, no run, nothing a runtime sees. A
    /// conversation about a project proposes one ticket in it; one of the whole workspace
    /// proposes children for the projects: confirming creates a workspace ticket (the parent) and
    /// the children linked to it (S5, T7.1).
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Domain`] for text out of bounds, children from a
    /// conversation about a project, or none from one of the whole workspace;
    /// [`DomainError::AgentDeleted`] and [`WorkError::Conflict`] when the conversation is closed
    /// or already has five proposals waiting.
    pub async fn propose_ticket(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
        proposal: ProposeTicket,
    ) -> Result<TicketProposal, WorkError> {
        let conversation = self.conversation_in(workspace, id).await?;
        if conversation.agent_deleted {
            return Err(DomainError::AgentDeleted.into());
        }
        if conversation.status == ConversationStatus::Closed {
            return Err(WorkError::Conflict("the conversation is closed".to_owned()));
        }
        let ticket = ProposedTicket::new(
            &proposal.title,
            &proposal.description,
            &proposal.acceptance_criteria,
        )?;
        let children = proposal
            .children
            .iter()
            .map(|c| {
                ProposedChild::new(&c.project, &c.title, &c.description, &c.acceptance_criteria)
            })
            .collect::<Result<Vec<_>, _>>()?;
        match (&conversation.project, children.is_empty()) {
            (Some(_), false) => {
                return Err(DomainError::Invalid(
                    "only the agent of a whole workspace proposes children".to_owned(),
                )
                .into());
            }
            (None, true) => {
                return Err(DomainError::Invalid(
                    "a proposal of the whole workspace names the projects it is for (children)"
                        .to_owned(),
                )
                .into());
            }
            _ => {}
        }
        let proposal = TicketProposal::pending(
            ProposalId::new(self.ids.next_id()),
            id.clone(),
            ticket,
            children,
            self.clock.now_ms(),
        )?;
        self.store.add_proposal(&proposal).await?;
        Ok(proposal)
    }

    /// The proposal a turn makes: the conversation is the turn's.
    ///
    /// # Errors
    /// As [`ControlPlane::propose_ticket`].
    pub async fn propose_ticket_of_turn(
        &self,
        run: &Run,
        proposal: ProposeTicket,
    ) -> Result<TicketProposal, WorkError> {
        let conversation = self.conversation_of_turn(run).await?;
        self.propose_ticket(&conversation.workspace, &conversation.id, proposal)
            .await
    }

    /// The proposals of a conversation of `workspace`, oldest first, each with the tickets it made.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn proposals_in(
        &self,
        workspace: &WorkspaceName,
        id: &ConversationId,
    ) -> Result<Vec<ProposalView>, WorkError> {
        self.conversation_in(workspace, id).await?;
        let mut views = Vec::new();
        for proposal in self.store.proposals_of(id).await? {
            views.push(self.view_of(proposal).await?);
        }
        Ok(views)
    }

    async fn view_of(&self, proposal: TicketProposal) -> Result<ProposalView, WorkError> {
        let mut tickets = Vec::new();
        for id in &proposal.tickets {
            tickets.push(self.required_ticket_by_id(id).await?);
        }
        let parent = tickets.iter().find_map(|ticket| ticket.parent.clone());
        Ok(ProposalView {
            proposal,
            tickets,
            parent,
        })
    }

    async fn pending_proposal(
        &self,
        workspace: &WorkspaceName,
        conversation: &ConversationId,
        id: &ProposalId,
        confirming: bool,
    ) -> Result<(crate::work::domain::Conversation, TicketProposal), WorkError> {
        let conversation = self.conversation_in(workspace, conversation).await?;
        let proposal = match self.store.proposal(id).await? {
            Some(found) if found.conversation == conversation.id => found,
            _ => return Err(not_found("proposal", id.as_str())),
        };
        if proposal.status != ProposalStatus::Pending {
            return Err(WorkError::Conflict(format!(
                "this proposal was already {}",
                proposal.status.as_str()
            )));
        }
        if conversation.agent_deleted {
            return Err(DomainError::AgentDeleted.into());
        }
        if confirming {
            still_open(&conversation)?;
        }
        Ok((conversation, proposal))
    }

    /// A person confirms a proposal: its ticket(s) are created in the conversation's project,
    /// assigned to the conversation's agent and linked to the conversation (origin
    /// `conversation`), and a normal work run is queued for each, in one atomic step. The run's
    /// prompt comes from the ticket alone: no transcript and no session of the conversation. A
    /// proposal of the whole workspace also creates the workspace ticket that is the parent of
    /// the children, in the same step; it has no run (S5, T7.1), and the workspace must have a
    /// ticket key prefix. Confirming twice is a [`WorkError::Conflict`] and never makes a second
    /// ticket.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for the conversation, the proposal or a child's project;
    /// [`WorkError::Conflict`] when it was decided or the agent is not assigned to a project;
    /// [`DomainError::AgentDeleted`].
    #[allow(clippy::too_many_lines)] // one atomic story: targets, parent, runs, decision, events
    pub async fn confirm_proposal(
        &self,
        workspace: &WorkspaceName,
        conversation: &ConversationId,
        id: &ProposalId,
    ) -> Result<ProposalView, WorkError> {
        let (conversation, proposal) = self
            .pending_proposal(workspace, conversation, id, true)
            .await?;
        let targets = targets_of(&conversation, &proposal);
        let now = self.clock.now_ms();
        let mut changes = Changes::default();
        let mut made: Vec<(TicketId, RunId)> = Vec::new();
        // A workspace proposal hangs its children from a workspace ticket when the workspace takes
        // tickets (it has a prefix); without one the children are made alone, as before T7.1.
        let takes_tickets = conversation.project.is_none()
            && self
                .store
                .workspace(&conversation.workspace)
                .await?
                .is_some_and(|found| found.key_prefix.is_some());
        let parent = if takes_tickets {
            let workspace_ticket = TicketId::new(self.ids.next_id());
            changes.new_workspace_tickets.push(NewWorkspaceTicket {
                id: workspace_ticket.clone(),
                workspace: conversation.workspace.clone(),
                draft: TicketDraft {
                    title: proposal.ticket.title.clone(),
                    description: proposal.ticket.ticket_description(),
                    origin: Origin::Conversation,
                    status: TicketStatus::Backlog,
                },
                conversation: Some(conversation.id.clone()),
                creation: None,
                created_at: now,
            });
            Some(workspace_ticket)
        } else {
            None
        };
        for (name, proposed) in targets {
            let project = self.project_in(workspace, &name).await?;
            if !self
                .store
                .agents_of_project(&project.name)
                .await?
                .contains(&conversation.agent)
            {
                return Err(WorkError::Conflict(format!(
                    "the agent {} is not assigned to the project {}",
                    conversation.agent, project.name
                )));
            }
            let ticket_id = TicketId::new(self.ids.next_id());
            let run_id = RunId::new(self.ids.next_id());
            changes.new_tickets.push(NewTicket {
                id: ticket_id.clone(),
                project: project.name.clone(),
                draft: TicketDraft {
                    title: proposed.title.clone(),
                    description: proposed.ticket_description(),
                    origin: Origin::Conversation,
                    status: TicketStatus::Todo,
                },
                agent: Some(conversation.agent.clone()),
                conversation: Some(conversation.id.clone()),
                creation: None,
                created_at: now,
            });
            let profile = self.profile_of(&project, Some(&conversation.agent)).await?;
            changes.new_runs.push(
                Run::enqueue(
                    run_id.clone(),
                    ticket_id.clone(),
                    &project.name,
                    &profile,
                    now,
                )
                .for_agent(Some(conversation.agent.clone())),
            );
            if let Some(parent) = &parent {
                changes.parents.push(ParentLink {
                    child: ticket_id.clone(),
                    parent: parent.clone(),
                });
            }
            made.push((ticket_id, run_id));
        }
        changes.proposal_decisions.push(ProposalDecision {
            id: proposal.id.clone(),
            status: ProposalStatus::Confirmed,
            tickets: made.iter().map(|(ticket, _)| ticket.clone()).collect(),
            at: now,
        });
        let committed = self.store.commit(changes).await?;
        for ticket in committed
            .workspace_tickets
            .iter()
            .map(|t| &t.key)
            .chain(committed.tickets.iter().map(|t| &t.key))
        {
            self.bus.publish(DomainEvent::TicketCreated {
                ticket: ticket.clone(),
            });
        }
        for ((ticket_id, run_id), ticket) in made.iter().zip(&committed.tickets) {
            debug_assert_eq!(&ticket.id, ticket_id);
            self.bus.publish(DomainEvent::RunQueued {
                run: run_id.clone(),
                ticket: ticket.key.clone(),
            });
        }
        self.waker.wake();
        let decided = self
            .store
            .proposal(&proposal.id)
            .await?
            .ok_or_else(|| not_found("proposal", proposal.id.as_str()))?;
        self.view_of(decided).await
    }

    /// A person turns a proposal down: nothing is created, and it cannot be confirmed later.
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Conflict`] when it was decided;
    /// [`DomainError::AgentDeleted`].
    pub async fn reject_proposal(
        &self,
        workspace: &WorkspaceName,
        conversation: &ConversationId,
        id: &ProposalId,
    ) -> Result<ProposalView, WorkError> {
        let (_, proposal) = self
            .pending_proposal(workspace, conversation, id, false)
            .await?;
        let mut changes = Changes::default();
        changes.proposal_decisions.push(ProposalDecision {
            id: proposal.id.clone(),
            status: ProposalStatus::Rejected,
            tickets: Vec::new(),
            at: self.clock.now_ms(),
        });
        self.store.commit(changes).await?;
        let decided = self
            .store
            .proposal(&proposal.id)
            .await?
            .ok_or_else(|| not_found("proposal", proposal.id.as_str()))?;
        self.view_of(decided).await
    }
}

/// A closed conversation is history: its proposals can be turned down, never turned into work.
fn still_open(conversation: &crate::work::domain::Conversation) -> Result<(), WorkError> {
    if conversation.status == crate::work::domain::ConversationStatus::Closed {
        return Err(WorkError::Conflict(
            "this conversation is closed: its proposals can only be rejected".to_owned(),
        ));
    }
    Ok(())
}

/// The project tickets a confirmed proposal makes, with their projects: a project proposal
/// creates its own ticket (and its children's); a whole-workspace one creates its children's
/// (its own ticket is the workspace parent, made by the caller).
fn targets_of<'a>(
    conversation: &crate::work::domain::Conversation,
    proposal: &'a TicketProposal,
) -> Vec<(String, &'a ProposedTicket)> {
    let mut targets: Vec<(String, &ProposedTicket)> = Vec::new();
    if let Some(project) = &conversation.project {
        targets.push((project.clone(), &proposal.ticket));
    }
    targets.extend(
        proposal
            .children
            .iter()
            .map(|c| (c.project.clone(), &c.ticket)),
    );
    targets
}
