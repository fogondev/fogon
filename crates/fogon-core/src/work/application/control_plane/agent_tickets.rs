//! Tickets made by agents (S13, T7.2, D160): how one agent hands work to another. The agent calls
//! `create_ticket` from a run; the ticket goes straight to the queue (a project ticket) or to the
//! backlog (a workspace ticket) with origin `agent`, its creator and its depth in the chain. What
//! an agent may do is the platform's to say, never the call's: the agent is the run's, the
//! workspace is the run's project's, and the arguments name only the work and where it goes.

use super::{ControlPlane, WorkError};
use crate::work::application::ports::{Changes, DomainEvent, NewTicket, NewWorkspaceTicket};
use crate::work::domain::{
    Agent, AgentName, CanCreate, Creation, MAX_CHAIN_DEPTH, MAX_CREATED_PER_RUN, Origin,
    ProposedTicket, Run, RunId, TicketDraft, TicketId, TicketKey, TicketStatus,
};

/// What an agent asks to create (the arguments of `create_ticket`, checked here).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateAgentTicket {
    /// One line.
    pub title: String,
    /// What to do and why.
    pub description: String,
    /// How a person will know it is done.
    pub acceptance_criteria: Vec<String>,
    /// The project it is for; none: a ticket of the workspace.
    pub project: Option<String>,
    /// The agent that takes it, one assigned to the project; none: the project's default.
    pub agent: Option<AgentName>,
}

/// What a created ticket is, for the agent that made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTicket {
    /// Its key.
    pub key: TicketKey,
    /// Where it stands: `todo` with a run for a project ticket, `backlog` for a workspace one.
    pub status: TicketStatus,
    /// The run queued for it; none for a workspace ticket.
    pub run: Option<RunId>,
    /// The agent that takes it, when it has one.
    pub agent: Option<AgentName>,
    /// How deep in a chain of tickets made by agents it is.
    pub depth: u32,
}

fn forbidden(reason: String) -> WorkError {
    WorkError::Forbidden(reason)
}

impl ControlPlane {
    /// Creates a ticket for the agent of `run`. `tainted` says the run's project has an agent that
    /// reads text from outside (D67): such a run creates nothing, so an injected prompt cannot
    /// turn into queued work.
    ///
    /// # Errors
    /// [`WorkError::Forbidden`] when the run is tainted, has no agent, the agent's `can_create`
    /// does not cover the target, the run's ticket is already at depth 2 or the run made 10
    /// tickets; [`WorkError::NotFound`] for a project not in the agent's workspace or an agent
    /// that does not exist; [`WorkError::Domain`] for a body out of bounds;
    /// [`WorkError::Conflict`] for a workspace without a ticket prefix.
    #[allow(clippy::too_many_lines)] // one story: who, where, limits, write, announce
    pub async fn create_ticket_as_agent(
        &self,
        run: &Run,
        request: CreateAgentTicket,
        tainted: bool,
    ) -> Result<AgentTicket, WorkError> {
        if tainted {
            return Err(forbidden(
                "a run that reads text from outside the workspace creates no tickets (D67)"
                    .to_owned(),
            ));
        }
        let content = ProposedTicket::new(
            &request.title,
            &request.description,
            &request.acceptance_criteria,
        )?;
        let creator_name = run
            .agent
            .clone()
            .ok_or_else(|| forbidden("this run has no agent".to_owned()))?;
        let home = self.project(&run.project).await?;
        let workspace = home.workspace.clone();
        let creator: Agent = self
            .store
            .agent(&workspace, &creator_name)
            .await?
            .ok_or_else(|| WorkError::NotFound {
                kind: "agent",
                id: crate::shared::domain::quote(creator_name.as_str()),
            })?;
        let assigned = self
            .store
            .projects_of_agent(&workspace, &creator_name)
            .await?;
        let scope = creator.creates(assigned.len());

        // Where it goes: a project of the agent's own workspace, or the workspace itself.
        let target = match &request.project {
            Some(name) => Some(self.project_in(&workspace, name).await?),
            None => None,
        };
        let allowed = match (&target, scope) {
            (_, CanCreate::None) | (None, CanCreate::Projects) => false,
            (Some(project), CanCreate::Projects) => assigned.contains(&project.name),
            (_, CanCreate::Workspace) => true,
        };
        if !allowed {
            let wanted = target.as_ref().map_or_else(
                || "tickets of the workspace".to_owned(),
                |project| format!("tickets of the project {}", project.name),
            );
            return Err(forbidden(format!(
                "the agent {creator_name} may not create {wanted}: its can_create is {}",
                scope.as_str()
            )));
        }

        let from = self.required_ticket_by_id(&run.ticket).await?;
        if from.chain_depth() >= MAX_CHAIN_DEPTH {
            return Err(forbidden(format!(
                "this ticket is at chain depth {MAX_CHAIN_DEPTH}, the deepest a chain of tickets made by agents goes"
            )));
        }
        if self.store.tickets_created_by_run(&run.id).await? >= MAX_CREATED_PER_RUN {
            return Err(forbidden(format!(
                "a run creates at most {MAX_CREATED_PER_RUN} tickets"
            )));
        }
        let creation = Creation {
            agent: creator_name.clone(),
            run: run.id.clone(),
            depth: from.chain_depth() + 1,
        };
        let now = self.clock.now_ms();
        let id = TicketId::new(self.ids.next_id());
        let mut changes = Changes {
            created_by_run_at_most: Some((run.id.clone(), MAX_CREATED_PER_RUN)),
            ..Changes::default()
        };

        let Some(project) = target else {
            // A ticket of the workspace: planning for people and agents to read; no run.
            changes.new_workspace_tickets.push(NewWorkspaceTicket {
                id,
                workspace,
                draft: TicketDraft {
                    title: content.title.clone(),
                    description: content.ticket_description(),
                    origin: Origin::Agent,
                    status: TicketStatus::Backlog,
                },
                conversation: None,
                creation: Some(creation.clone()),
                created_at: now,
            });
            let made = self
                .store
                .commit(changes)
                .await?
                .workspace_tickets
                .into_iter()
                .next()
                .ok_or_else(|| {
                    WorkError::Corrupt("the store did not return the ticket".to_owned())
                })?;
            self.bus.publish(DomainEvent::TicketCreated {
                ticket: made.key.clone(),
            });
            return Ok(AgentTicket {
                key: made.key,
                status: made.status,
                run: None,
                agent: None,
                depth: creation.depth,
            });
        };

        // A ticket of a project: its agent is the one named (assigned to the project) or the
        // project's default; the run is queued for it in the same step.
        let takes = match request.agent {
            Some(name) => {
                if self.store.agent(&project.workspace, &name).await?.is_none() {
                    return Err(WorkError::NotFound {
                        kind: "agent",
                        id: crate::shared::domain::quote(name.as_str()),
                    });
                }
                if !self
                    .store
                    .agents_of_project(&project.name)
                    .await?
                    .contains(&name)
                {
                    return Err(forbidden(format!(
                        "the agent {name} is not assigned to the project {}",
                        project.name
                    )));
                }
                Some(name)
            }
            None => project.default_agent.clone(),
        };
        let profile = self.profile_of(&project, takes.as_ref()).await?;
        let run_id = RunId::new(self.ids.next_id());
        changes.new_tickets.push(NewTicket {
            id: id.clone(),
            project: project.name.clone(),
            draft: TicketDraft {
                title: content.title.clone(),
                description: content.ticket_description(),
                origin: Origin::Agent,
                status: TicketStatus::Todo,
            },
            agent: takes.clone(),
            conversation: None,
            creation: Some(creation.clone()),
            created_at: now,
        });
        changes.new_runs.push(
            crate::work::domain::Run::enqueue(run_id.clone(), id, &project.name, &profile, now)
                .for_agent(takes.clone()),
        );
        let made = self
            .store
            .commit(changes)
            .await?
            .tickets
            .into_iter()
            .next()
            .ok_or_else(|| WorkError::Corrupt("the store did not return the ticket".to_owned()))?;
        self.bus.publish(DomainEvent::TicketCreated {
            ticket: made.key.clone(),
        });
        self.bus.publish(DomainEvent::RunQueued {
            run: run_id.clone(),
            ticket: made.key.clone(),
        });
        self.waker.wake();
        Ok(AgentTicket {
            key: made.key,
            status: made.status,
            run: Some(run_id),
            agent: takes,
            depth: creation.depth,
        })
    }
}
