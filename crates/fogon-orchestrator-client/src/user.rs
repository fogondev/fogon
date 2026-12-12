//! The user's side: the routes `fogond` and the CLI use. A plain client now; R5 puts it behind the
//! `ControlPlane` port of `fogond`.

use fogon_core::work::application::wire::{
    AgentDto, AgentRefBody, AgentTemplateDto, AppliedTriggerDto, AuditEntryDto, ConversationDto,
    ConversationMessageDto, CreateAgentBody, CreateRegistrationBody, CreateTicketBody,
    CreateTokenBody, CreateWorkspaceBody, CreateWorkspaceTicketBody, GuardrailsDto, McpServerDto,
    MessageDto, MoveTicketBody, OpenConversationBody, PostConversationMessageBody, PostMessageBody,
    PostedDto, ProfileDto, ProjectDto, ProjectStatsDto, ProposalDto, PutAgentBody, PutSecretBody,
    PutTriggerBody, RunDto, RuntimeDto, SandboxDto, SecretDto, SetWorkspacePrefixBody, TalkDto,
    TicketDto, TokenDto, TriggerDto, WorkspaceDto, WorkspaceTicketDto,
};
use fogon_core::work::application::{
    AgentOverrides, ConversationFilter, CreateTicket, CreateWorkspaceTicket, OpenConversation,
    PostMessage, Posted, WorkError, WorkspaceTicketView,
};
use fogon_core::work::domain::{
    Agent, AgentName, Conversation, ConversationId, ConversationMessage, DomainError, Message,
    Project, Run, RunEvent, RunId, SecretName, SecretScope, Ticket, TicketKey, TicketStatus,
    Trigger, TriggerName, WorkspaceName,
};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

use crate::config::ConfigError;
use crate::conn::{Connection, Subject, Timeouts, Wait};
use crate::stream::EventStream;

/// A client of the user routes (and, with an admin token, the token routes).
#[derive(Debug, Clone)]
pub struct UserClient {
    conn: Connection,
    /// The workspace the routes name; none uses the paths without one, which mean the token's
    /// own workspace (`default` for a token from before workspaces, and for the operator's).
    workspace: Option<WorkspaceName>,
}

fn posted(dto: PostedDto) -> Result<Posted, WorkError> {
    let message = dto.message.ok_or_else(|| {
        WorkError::Unavailable("the orchestrator sent an unreadable answer".to_owned())
    })?;
    Ok(Posted {
        ticket: Ticket::try_from(dto.ticket)?,
        message: Message::try_from(message)?,
        run: dto.run.map(Run::try_from).transpose()?,
        created: dto.created,
        replayed: dto.replayed,
    })
}

fn agents_of(found: Agents) -> Result<Vec<Agent>, WorkError> {
    Ok(found
        .agents
        .into_iter()
        .map(Agent::try_from)
        .collect::<Result<_, _>>()?)
}

#[derive(Deserialize)]
struct Projects {
    projects: Vec<ProjectDto>,
}

#[derive(Deserialize)]
struct Agents {
    agents: Vec<AgentDto>,
}

#[derive(Deserialize)]
struct Templates {
    templates: Vec<AgentTemplateDto>,
}

#[derive(Deserialize)]
struct Tickets {
    tickets: Vec<TicketDto>,
}

#[derive(Deserialize)]
struct Messages {
    messages: Vec<MessageDto>,
}

#[derive(Deserialize)]
struct Conversations {
    conversations: Vec<ConversationDto>,
}

#[derive(Deserialize)]
struct Proposals {
    proposals: Vec<ProposalDto>,
}

#[derive(Deserialize)]
struct ConversationMessages {
    messages: Vec<ConversationMessageDto>,
}

#[derive(Deserialize)]
struct Runs {
    runs: Vec<RunDto>,
}

#[derive(Deserialize)]
struct Events {
    events: Vec<fogon_core::work::application::wire::EventDto>,
}

#[derive(Deserialize)]
struct Runtimes {
    runtimes: Vec<RuntimeDto>,
}

#[derive(Deserialize)]
struct Stats {
    projects: Vec<ProjectStatsDto>,
}

impl UserClient {
    /// A client with a user (or admin) token.
    ///
    /// # Errors
    /// [`ConfigError`] for a URL that is not https (loopback http is fine) or a token that cannot
    /// be sent.
    pub fn new(base_url: &str, token: &str) -> Result<Self, ConfigError> {
        Self::with_timeouts(base_url, token, Timeouts::default())
    }

    /// Like [`new`](Self::new) with explicit timeouts.
    ///
    /// # Errors
    /// As [`new`](Self::new).
    pub fn with_timeouts(
        base_url: &str,
        token: &str,
        timeouts: Timeouts,
    ) -> Result<Self, ConfigError> {
        Ok(Self {
            conn: Connection::new(base_url, token, timeouts)?,
            workspace: None,
        })
    }

    /// The same client working in `workspace`: every route goes under
    /// `/v1/workspaces/{workspace}` (D140). The operator's token may use any workspace; any other
    /// token only its own, and the server answers `404` for another one.
    #[must_use]
    pub fn with_workspace(mut self, workspace: WorkspaceName) -> Self {
        self.workspace = Some(workspace);
        self
    }

    /// A copy of this client working in `workspace`; the original keeps its own. The daemon holds
    /// one client and asks it for the workspace each request names.
    #[must_use]
    pub fn in_workspace(&self, workspace: WorkspaceName) -> Self {
        self.clone().with_workspace(workspace)
    }

    /// The workspace the client names, if any.
    #[must_use]
    pub fn workspace(&self) -> Option<&WorkspaceName> {
        self.workspace.as_ref()
    }

    /// The path of a route of the user or admin side: under the workspace when one is set.
    fn scoped(&self, tail: &str) -> String {
        match &self.workspace {
            Some(workspace) => format!("/v1/workspaces/{workspace}{tail}"),
            None => format!("/v1{tail}"),
        }
    }

    /// The workspaces the token can see: all of them for the operator, its own for any other.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspaces(&self) -> Result<Vec<WorkspaceDto>, WorkError> {
        #[derive(Deserialize)]
        struct Workspaces {
            workspaces: Vec<WorkspaceDto>,
        }
        let found: Workspaces = self.get("/v1/workspaces").await?;
        Ok(found.workspaces)
    }

    /// Creates a workspace; one that exists is returned as it is. Needs the operator's token.
    ///
    /// # Errors
    /// [`WorkError::Domain`] for an invalid name; [`WorkError::Unavailable`] when the token is
    /// refused (only the operator creates workspaces).
    pub async fn create_workspace(&self, name: &str) -> Result<WorkspaceDto, WorkError> {
        self.create_workspace_with_prefix(name, None).await
    }

    /// Creates a workspace with the prefix of its own tickets (S5); `None` leaves it without.
    ///
    /// # Errors
    /// As [`create_workspace`](Self::create_workspace); [`WorkError::Domain`] for a bad prefix and
    /// [`WorkError::Conflict`] when it is taken.
    pub async fn create_workspace_with_prefix(
        &self,
        name: &str,
        key_prefix: Option<&str>,
    ) -> Result<WorkspaceDto, WorkError> {
        self.send(
            Method::POST,
            "/v1/workspaces",
            &CreateWorkspaceBody {
                name: name.to_owned(),
                key_prefix: key_prefix.map(str::to_owned),
            },
        )
        .await
    }

    /// Sets or clears (`None`) the prefix of the workspace's own tickets; needs an admin's token.
    ///
    /// # Errors
    /// [`WorkError::Domain`] for a bad prefix; [`WorkError::Conflict`] when it is taken or the
    /// workspace has tickets.
    pub async fn set_workspace_key_prefix(
        &self,
        workspace: &WorkspaceName,
        key_prefix: Option<&str>,
    ) -> Result<WorkspaceDto, WorkError> {
        self.send(
            Method::PATCH,
            &format!("/v1/workspaces/{workspace}"),
            &SetWorkspacePrefixBody {
                key_prefix: key_prefix.map(str::to_owned),
            },
        )
        .await
    }

    /// Creates a workspace ticket (S5, D142) in the backlog.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when the workspace has no ticket key prefix.
    pub async fn create_workspace_ticket(
        &self,
        create: &CreateWorkspaceTicket,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let dto: WorkspaceTicketDto = self
            .send(
                Method::POST,
                &self.scoped("/workspace-tickets"),
                &CreateWorkspaceTicketBody {
                    title: create.title.clone(),
                    description: create.description.clone(),
                    origin: Some(create.origin.as_str().to_owned()),
                },
            )
            .await?;
        Ok(WorkspaceTicketView::try_from(dto)?)
    }

    /// The workspace's own tickets (the inbox), newest first, with their children.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn workspace_tickets(
        &self,
        status: Option<TicketStatus>,
        limit: u32,
    ) -> Result<Vec<WorkspaceTicketView>, WorkError> {
        #[derive(Deserialize)]
        struct Found {
            tickets: Vec<WorkspaceTicketDto>,
        }
        let mut path = self.scoped(&format!("/workspace-tickets?limit={limit}"));
        if let Some(status) = status {
            path.push_str("&status=");
            path.push_str(status.as_str());
        }
        let found: Found = self.get(&path).await?;
        Ok(found
            .tickets
            .into_iter()
            .map(WorkspaceTicketView::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// A workspace ticket by key, with its children.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn workspace_ticket(
        &self,
        key: &TicketKey,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let dto: WorkspaceTicketDto = self
            .get(&self.scoped(&format!("/workspace-tickets/{key}")))
            .await?;
        Ok(WorkspaceTicketView::try_from(dto)?)
    }

    /// Moves a workspace ticket that has no children.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] for a parent with children or `todo`; [`WorkError::Domain`] for a
    /// move the table does not declare.
    pub async fn move_workspace_ticket(
        &self,
        key: &TicketKey,
        to: TicketStatus,
    ) -> Result<WorkspaceTicketView, WorkError> {
        let dto: WorkspaceTicketDto = self
            .send(
                Method::PATCH,
                &self.scoped(&format!("/workspace-tickets/{key}")),
                &MoveTicketBody {
                    status: to.as_str().to_owned(),
                },
            )
            .await?;
        Ok(WorkspaceTicketView::try_from(dto)?)
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T, WorkError> {
        self.conn
            .json(
                Method::GET,
                path,
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await
    }

    async fn send<T: serde::de::DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &(impl serde::Serialize + Sync),
    ) -> Result<T, WorkError> {
        self.conn
            .json(method, path, Some(body), Wait::Request, Subject::default())
            .await
    }

    /// Whether the orchestrator is up (it answers with this token too).
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when it cannot be reached or refuses the token.
    pub async fn check(&self) -> Result<(), WorkError> {
        self.projects().await.map(|_| ())
    }

    /// The projects, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        let found: Projects = self.get(&self.scoped("/projects")).await?;
        Ok(found
            .projects
            .into_iter()
            .map(Project::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// Creates or updates a project and its profile.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when the key prefix is taken or changes on a project with tickets.
    pub async fn apply_project(&self, project: &Project) -> Result<Project, WorkError> {
        let dto: ProjectDto = self
            .send(
                Method::PUT,
                &self.scoped(&format!("/projects/{}", project.name)),
                &ProjectDto::from(project),
            )
            .await?;
        Ok(Project::try_from(dto)?)
    }

    /// The registered runtimes and whether they are online.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn runtimes(&self) -> Result<Vec<RuntimeDto>, WorkError> {
        let found: Runtimes = self.get(&self.scoped("/runtimes")).await?;
        Ok(found.runtimes)
    }

    /// Creates a ticket.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project.
    pub async fn create_ticket(&self, create: &CreateTicket) -> Result<Posted, WorkError> {
        self.create_ticket_under(create, None).await
    }

    /// Creates a ticket that is a child of a workspace ticket (S5, D142).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or parent; [`WorkError::Domain`] when the
    /// parent is a project ticket (two levels only).
    pub async fn create_ticket_under(
        &self,
        create: &CreateTicket,
        parent: Option<&TicketKey>,
    ) -> Result<Posted, WorkError> {
        let body = CreateTicketBody {
            title: create.title.clone(),
            description: create.description.clone(),
            origin: Some(create.origin.as_str().to_owned()),
            send_to_work: create.send_to_work,
            parent: parent.map(ToString::to_string),
        };
        let dto: PostedDto = self
            .send(
                Method::POST,
                &self.scoped(&format!("/projects/{}/tickets", create.project)),
                &body,
            )
            .await?;
        posted(dto)
    }

    /// Posts a human message: it continues the ticket's thread, or starts a ticket without one.
    ///
    /// # Errors
    /// [`WorkError::NotFound`], [`WorkError::Domain`] for an empty or too long message.
    pub async fn post_message(&self, post: &PostMessage) -> Result<Posted, WorkError> {
        let body = PostMessageBody {
            text: post.text.clone(),
            submission_id: post.submission_id.clone(),
            origin: Some(post.origin.as_str().to_owned()),
        };
        let path = match &post.ticket {
            Some(key) => self.scoped(&format!("/tickets/{key}/messages")),
            None => self.scoped(&format!("/projects/{}/messages", post.project)),
        };
        let dto: PostedDto = self.send(Method::POST, &path, &body).await?;
        posted(dto)
    }

    /// A project's tickets, newest first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn tickets(
        &self,
        project: &str,
        status: Option<TicketStatus>,
        limit: u32,
    ) -> Result<Vec<Ticket>, WorkError> {
        let mut path = self.scoped(&format!("/projects/{project}/tickets?limit={limit}"));
        if let Some(status) = status {
            path.push_str("&status=");
            path.push_str(status.as_str());
        }
        let found: Tickets = self.get(&path).await?;
        Ok(found
            .tickets
            .into_iter()
            .map(Ticket::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// A ticket by key.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        let dto: TicketDto = self.get(&self.scoped(&format!("/tickets/{key}"))).await?;
        Ok(Ticket::try_from(dto)?)
    }

    /// Moves a ticket along the state table.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] for a move the table does not declare.
    pub async fn move_ticket(
        &self,
        key: &TicketKey,
        to: TicketStatus,
    ) -> Result<Ticket, WorkError> {
        let dto: TicketDto = self
            .send(
                Method::PATCH,
                &self.scoped(&format!("/tickets/{key}")),
                &MoveTicketBody {
                    status: to.as_str().to_owned(),
                },
            )
            .await?;
        Ok(Ticket::try_from(dto)?)
    }

    /// Cancels a ticket and its runs.
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when it is done or already cancelled.
    pub async fn cancel_ticket(&self, key: &TicketKey) -> Result<Ticket, WorkError> {
        let dto: TicketDto = self
            .conn
            .json(
                Method::POST,
                &self.scoped(&format!("/tickets/{key}/cancel")),
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await?;
        Ok(Ticket::try_from(dto)?)
    }

    /// The thread of a ticket after `after`.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn thread(
        &self,
        key: &TicketKey,
        after: u32,
        limit: u32,
    ) -> Result<Vec<Message>, WorkError> {
        let found: Messages = self
            .get(&self.scoped(&format!(
                "/tickets/{key}/messages?after={after}&limit={limit}"
            )))
            .await?;
        Ok(found
            .messages
            .into_iter()
            .map(Message::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// Opens a conversation with an agent (S9): it creates no ticket and no run.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an agent or project that is not in the workspace;
    /// [`WorkError::Conflict`] for an agent not assigned to the project.
    pub async fn open_conversation(
        &self,
        request: &OpenConversation,
    ) -> Result<Conversation, WorkError> {
        let body = OpenConversationBody {
            agent: request.agent.to_string(),
            project: request.project.clone(),
            title: request.title.clone(),
        };
        let dto: ConversationDto = self
            .send(Method::POST, &self.scoped("/conversations"), &body)
            .await?;
        Ok(Conversation::try_from(dto)?)
    }

    /// The conversations of the workspace, most recently updated first.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn conversations(
        &self,
        filter: &ConversationFilter,
        limit: u32,
    ) -> Result<Vec<Conversation>, WorkError> {
        let mut path = self.scoped(&format!("/conversations?limit={limit}"));
        if let Some(agent) = &filter.agent {
            path.push_str("&agent=");
            path.push_str(agent.as_str());
        }
        if let Some(project) = &filter.project {
            path.push_str("&project=");
            path.push_str(project);
        }
        let found: Conversations = self.get(&path).await?;
        Ok(found
            .conversations
            .into_iter()
            .map(Conversation::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// A conversation by id.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation(&self, id: &ConversationId) -> Result<Conversation, WorkError> {
        let dto: ConversationDto = self
            .get(&self.scoped(&format!("/conversations/{id}")))
            .await?;
        Ok(Conversation::try_from(dto)?)
    }

    /// The messages of a conversation after `after`, in order.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation_messages(
        &self,
        id: &ConversationId,
        after: u32,
        limit: u32,
    ) -> Result<Vec<ConversationMessage>, WorkError> {
        let found: ConversationMessages = self
            .get(&self.scoped(&format!(
                "/conversations/{id}/messages?after={after}&limit={limit}"
            )))
            .await?;
        Ok(found
            .messages
            .into_iter()
            .map(ConversationMessage::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// Posts a human message to a conversation: it only appends to the thread.
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Domain`] for an empty or too long text;
    /// [`WorkError::Conflict`] when the conversation is closed.
    pub async fn post_conversation_message(
        &self,
        id: &ConversationId,
        text: &str,
    ) -> Result<ConversationMessage, WorkError> {
        let body = PostConversationMessageBody {
            text: text.to_owned(),
        };
        let dto: ConversationMessageDto = self
            .send(
                Method::POST,
                &self.scoped(&format!("/conversations/{id}/messages")),
                &body,
            )
            .await?;
        Ok(ConversationMessage::try_from(dto)?)
    }

    /// Closes a conversation; closing a closed one changes nothing.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn close_conversation(&self, id: &ConversationId) -> Result<Conversation, WorkError> {
        let dto: ConversationDto = self
            .conn
            .json(
                Method::POST,
                &self.scoped(&format!("/conversations/{id}/close")),
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await?;
        Ok(Conversation::try_from(dto)?)
    }

    /// The ticket proposals of a conversation, oldest first.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation_proposals(
        &self,
        id: &ConversationId,
    ) -> Result<Vec<ProposalDto>, WorkError> {
        let found: Proposals = self
            .get(&self.scoped(&format!("/conversations/{id}/proposals")))
            .await?;
        Ok(found.proposals)
    }

    /// Confirms a proposal: its ticket(s) are created and their work runs queued (T5.4).
    ///
    /// # Errors
    /// [`WorkError::NotFound`]; [`WorkError::Conflict`] when it was already decided;
    /// [`WorkError::Domain`] (`AgentDeleted`) when the conversation's agent was deleted.
    pub async fn confirm_proposal(
        &self,
        id: &ConversationId,
        proposal: &str,
    ) -> Result<ProposalDto, WorkError> {
        self.decide_proposal(id, proposal, "confirm").await
    }

    /// Rejects a proposal: nothing is created.
    ///
    /// # Errors
    /// As [`UserClient::confirm_proposal`].
    pub async fn reject_proposal(
        &self,
        id: &ConversationId,
        proposal: &str,
    ) -> Result<ProposalDto, WorkError> {
        self.decide_proposal(id, proposal, "reject").await
    }

    async fn decide_proposal(
        &self,
        id: &ConversationId,
        proposal: &str,
        decision: &str,
    ) -> Result<ProposalDto, WorkError> {
        self.conn
            .json(
                Method::POST,
                &self.scoped(&format!(
                    "/conversations/{id}/proposals/{proposal}/{decision}"
                )),
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await
    }

    /// The runs of a ticket, oldest first.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn runs(&self, key: &TicketKey) -> Result<Vec<Run>, WorkError> {
        let found: Runs = self
            .get(&self.scoped(&format!("/tickets/{key}/runs")))
            .await?;
        Ok(found
            .runs
            .into_iter()
            .map(Run::try_from)
            .collect::<Result<_, _>>()?)
    }

    /// The events of a run after `after`.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn run_events(
        &self,
        run: &RunId,
        after: u64,
        limit: u32,
    ) -> Result<Vec<RunEvent>, WorkError> {
        let found: Events = self
            .get(&self.scoped(&format!("/runs/{run}/events?after={after}&limit={limit}")))
            .await?;
        found
            .events
            .into_iter()
            .map(|event| event.into_event(run))
            .collect::<Result<_, _>>()
            .map_err(WorkError::from)
    }

    /// Runs and tokens by project and state.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn stats(&self) -> Result<Vec<ProjectStatsDto>, WorkError> {
        let found: Stats = self.get(&self.scoped("/stats")).await?;
        Ok(found.projects)
    }

    /// Opens the event stream, resuming after `last_event_id` when given.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the server refuses (`too_many_streams` included).
    pub async fn events(&self, last_event_id: Option<&str>) -> Result<EventStream, WorkError> {
        let response = self
            .conn
            .send_with(
                Method::GET,
                &self.scoped("/events"),
                None::<&()>,
                Wait::Open,
                Subject::default(),
                last_event_id.map(|id| ("last-event-id", id)),
            )
            .await?;
        Ok(EventStream::new(response))
    }

    /// Issues a user token (an admin one with `admin`). Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the token is refused.
    pub async fn create_token(&self, label: &str, admin: bool) -> Result<TokenDto, WorkError> {
        self.send(
            Method::POST,
            &self.scoped("/tokens"),
            &CreateTokenBody {
                label: label.to_owned(),
                admin,
            },
        )
        .await
    }

    /// Issues a one-time registration token. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the token is refused.
    pub async fn create_registration_token(
        &self,
        label: &str,
        ttl_seconds: Option<u32>,
    ) -> Result<TokenDto, WorkError> {
        self.send(
            Method::POST,
            &self.scoped("/runtimes/tokens"),
            &CreateRegistrationBody {
                label: label.to_owned(),
                ttl_seconds,
            },
        )
        .await
    }

    // ---- agents (D138)

    /// The agents of the workspace, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn agents(&self) -> Result<Vec<Agent>, WorkError> {
        let found: Agents = self.get(&self.scoped("/agents")).await?;
        agents_of(found)
    }

    /// An agent by name.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the workspace has no such agent.
    pub async fn agent(&self, name: &AgentName) -> Result<Agent, WorkError> {
        let dto: AgentDto = self.get(&self.scoped(&format!("/agents/{name}"))).await?;
        Ok(Agent::try_from(dto)?)
    }

    /// Creates an agent from a template (the generic one when none is named); `overrides` replace
    /// what the template gives. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown template; [`WorkError::Conflict`] when the name is
    /// taken.
    pub async fn create_agent(
        &self,
        name: &AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError> {
        let body = CreateAgentBody {
            name: name.to_string(),
            template: template.map(str::to_owned),
            instructions: overrides.instructions,
            profile: overrides.profile.as_ref().map(ProfileDto::from),
            provider: overrides.provider,
            model: overrides.model,
            effort: overrides.effort,
            skills: overrides.skills,
            max_parallel_runs: overrides.max_parallel_runs,
            talk: if overrides.talk.is_some() || overrides.talk_settings.is_some() {
                Some(TalkDto::of(
                    &overrides.talk.unwrap_or_default(),
                    &overrides.talk_settings.unwrap_or_default(),
                ))
            } else {
                None
            },
            guardrails: overrides.guardrails.as_ref().map(GuardrailsDto::from),
            sandbox: overrides
                .sandbox_image
                .map(|image| SandboxDto { image: Some(image) }),
            mcp_servers: overrides
                .mcp_servers
                .as_ref()
                .map(|servers| servers.iter().map(McpServerDto::from).collect()),
            harness: overrides.harness,
            can_create: overrides.can_create.map(|c| c.as_str().to_owned()),
        };
        let dto: AgentDto = self
            .send(Method::POST, &self.scoped("/agents"), &body)
            .await?;
        Ok(Agent::try_from(dto)?)
    }

    /// Replaces an agent that exists; its template is never changed by it. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the workspace has no such agent.
    pub async fn edit_agent(&self, agent: &Agent) -> Result<Agent, WorkError> {
        let body = PutAgentBody {
            name: agent.name.to_string(),
            instructions: agent.instructions.clone(),
            profile: ProfileDto::from(&agent.profile),
            skills: agent.skills.clone(),
            max_parallel_runs: agent.max_parallel_runs,
            talk: TalkDto::of(&agent.talk, &agent.talk_settings),
            guardrails: GuardrailsDto::from(&agent.guardrails),
            sandbox: SandboxDto {
                image: agent.sandbox_image.clone(),
            },
            mcp_servers: agent.mcp_servers.iter().map(McpServerDto::from).collect(),
            harness: agent.harness.clone(),
            can_create: agent.can_create.map(|c| c.as_str().to_owned()),
            template: None,
        };
        let dto: AgentDto = self
            .send(
                Method::PUT,
                &self.scoped(&format!("/agents/{}", agent.name)),
                &body,
            )
            .await?;
        Ok(Agent::try_from(dto)?)
    }

    /// Deletes an agent. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such agent; [`WorkError::Conflict`] while a project
    /// has it as its default.
    pub async fn delete_agent(&self, name: &AgentName) -> Result<(), WorkError> {
        self.no_body(Method::DELETE, &format!("/agents/{name}"))
            .await
    }

    /// The templates an agent can be created from, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn agent_templates(&self) -> Result<Vec<AgentTemplateDto>, WorkError> {
        let found: Templates = self.get(&self.scoped("/agent-templates")).await?;
        Ok(found.templates)
    }

    /// The agents assigned to a project, by name.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project.
    pub async fn project_agents(&self, project: &str) -> Result<Vec<Agent>, WorkError> {
        let found: Agents = self
            .get(&self.scoped(&format!("/projects/{project}/agents")))
            .await?;
        agents_of(found)
    }

    /// Assigns an agent to a project; assigning twice changes nothing. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or agent.
    pub async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        self.no_body(Method::PUT, &format!("/projects/{project}/agents/{agent}"))
            .await
    }

    /// Takes an agent off a project. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when it is not assigned; [`WorkError::Conflict`] for the project's
    /// default agent.
    pub async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        self.no_body(
            Method::DELETE,
            &format!("/projects/{project}/agents/{agent}"),
        )
        .await
    }

    /// Makes an agent the default of a project, assigning it when it was not. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown project or agent.
    pub async fn set_default_agent(
        &self,
        project: &str,
        agent: &AgentName,
    ) -> Result<Project, WorkError> {
        let dto: ProjectDto = self
            .send(
                Method::PUT,
                &self.scoped(&format!("/projects/{project}/default-agent")),
                &AgentRefBody {
                    agent: agent.to_string(),
                },
            )
            .await?;
        Ok(Project::try_from(dto)?)
    }

    /// Gives a ticket to another agent of its project. A member token is enough (ticket work, S3).
    ///
    /// # Errors
    /// [`WorkError::Conflict`] when the agent is not assigned to the ticket's project or the ticket
    /// has a run that is not over.
    pub async fn reassign_ticket(
        &self,
        key: &TicketKey,
        agent: &AgentName,
    ) -> Result<Ticket, WorkError> {
        let dto: TicketDto = self
            .send(
                Method::PUT,
                &self.scoped(&format!("/tickets/{key}/agent")),
                &AgentRefBody {
                    agent: agent.to_string(),
                },
            )
            .await?;
        Ok(Ticket::try_from(dto)?)
    }

    /// The secrets of the workspace: names, scopes and which runtimes hold one; never a
    /// ciphertext. Needs an admin token.
    ///
    /// # Errors
    /// A refusal for a member's token; [`WorkError::Unavailable`] and the like.
    pub async fn secrets(&self) -> Result<Vec<SecretDto>, WorkError> {
        #[derive(Deserialize)]
        struct Secrets {
            secrets: Vec<SecretDto>,
        }
        let found: Secrets = self.get(&self.scoped("/secrets")).await?;
        Ok(found.secrets)
    }

    /// Sets a secret end to end encrypted (S6): `value` is encrypted here, once for each runtime
    /// of `runtimes` (by name; every runtime of the workspace that has a public key when none),
    /// to that runtime's own key. The orchestrator receives ciphertext only. The ciphertexts
    /// replace the ones the secret had. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::Domain`] (invalid) when no runtime has a key, a named runtime does not exist
    /// or has no key, or the value is too large (the message names runtimes, never the value);
    /// [`WorkError::NotFound`] for an unknown agent or project.
    pub async fn set_secret(
        &self,
        scope: &SecretScope,
        name: &SecretName,
        value: &str,
        runtimes: Option<&[String]>,
    ) -> Result<SecretDto, WorkError> {
        let invalid = |text: String| WorkError::from(DomainError::Invalid(text));
        let known = self.runtimes().await?;
        let chosen: Vec<&RuntimeDto> = match runtimes {
            Some(names) => names
                .iter()
                .map(|wanted| {
                    known
                        .iter()
                        .find(|runtime| runtime.name == *wanted)
                        .ok_or_else(|| {
                            invalid(format!("the workspace has no runtime named {wanted}"))
                        })
                })
                .collect::<Result<_, _>>()?,
            None => known.iter().collect(),
        };
        let mut ciphertexts = BTreeMap::new();
        let mut keyless = Vec::new();
        for runtime in chosen {
            match &runtime.public_key {
                Some(key) => {
                    let sealed = crate::secrets::encrypt(value, std::slice::from_ref(key))
                        .map_err(invalid)?;
                    ciphertexts.insert(runtime.name.clone(), sealed);
                }
                None => keyless.push(runtime.name.clone()),
            }
        }
        if runtimes.is_some() && !keyless.is_empty() {
            return Err(invalid(format!(
                "runtime {} has no public key: run `fogon runtime key` on it first",
                keyless.join(", ")
            )));
        }
        if ciphertexts.is_empty() {
            return Err(invalid(
                "no runtime of the workspace has a public key to encrypt to: run `fogon runtime key` on a runtime first"
                    .to_owned(),
            ));
        }
        self.send(
            Method::PUT,
            &self.scoped(&format!("/secrets/{scope}/{name}")),
            &PutSecretBody { ciphertexts },
        )
        .await
    }

    /// Deletes a secret. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such secret.
    pub async fn delete_secret(
        &self,
        scope: &SecretScope,
        name: &SecretName,
    ) -> Result<(), WorkError> {
        self.no_body(Method::DELETE, &format!("/secrets/{scope}/{name}"))
            .await
    }

    /// A call with no body whose answer has none.
    async fn no_body(&self, method: Method, tail: &str) -> Result<(), WorkError> {
        self.conn
            .send(
                method,
                &self.scoped(tail),
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await
            .map(|_| ())
    }

    /// The triggers of the workspace, by name; never a secret.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn triggers(&self) -> Result<Vec<TriggerDto>, WorkError> {
        #[derive(Deserialize)]
        struct Triggers {
            triggers: Vec<TriggerDto>,
        }
        let found: Triggers = self.get(&self.scoped("/triggers")).await?;
        Ok(found.triggers)
    }

    /// Creates a trigger or replaces the configuration of one that exists (S13). A new one comes
    /// back with its webhook secret, shown once. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the agent or project is not in the workspace;
    /// [`WorkError::Conflict`] when the agent is not assigned to the project;
    /// [`WorkError::Domain`] for a bad event, repository or template.
    pub async fn put_trigger(
        &self,
        name: &TriggerName,
        trigger: &Trigger,
    ) -> Result<AppliedTriggerDto, WorkError> {
        self.send(
            Method::PUT,
            &self.scoped(&format!("/triggers/{name}")),
            &PutTriggerBody::from(trigger),
        )
        .await
    }

    /// Deletes a trigger. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such trigger.
    pub async fn delete_trigger(&self, name: &TriggerName) -> Result<(), WorkError> {
        self.no_body(Method::DELETE, &format!("/triggers/{name}"))
            .await
    }

    /// A new webhook secret for a trigger, shown once; the old one stops working. Needs an admin
    /// token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such trigger.
    pub async fn rotate_trigger_secret(&self, name: &TriggerName) -> Result<String, WorkError> {
        #[derive(Deserialize)]
        struct Rotated {
            secret: String,
        }
        let rotated: Rotated = self
            .send(
                Method::POST,
                &self.scoped(&format!("/triggers/{name}/secret")),
                &serde_json::json!({}),
            )
            .await?;
        Ok(rotated.secret)
    }

    /// Removes a runtime by id or name: its tokens stop working and its runs are released.
    /// Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when no registered runtime has that id or name.
    pub async fn revoke_runtime(&self, runtime: &str) -> Result<(), WorkError> {
        self.conn
            .send(
                Method::DELETE,
                &self.scoped(&format!("/runtimes/{runtime}")),
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await
            .map(|_| ())
    }

    /// The audit trail of the workspace, newest first, at most `limit` entries (the server's
    /// default when none): who did what, refused requests included. Needs an admin token (or the
    /// operator's).
    ///
    /// # Errors
    /// A refusal for a member's token; [`WorkError::Unavailable`] and the like.
    pub async fn audit(&self, limit: Option<u32>) -> Result<Vec<AuditEntryDto>, WorkError> {
        #[derive(Deserialize)]
        struct Entries {
            entries: Vec<AuditEntryDto>,
        }
        let path = match limit {
            Some(limit) => format!("{}?limit={limit}", self.scoped("/audit")),
            None => self.scoped("/audit"),
        };
        let found: Entries = self.get(&path).await?;
        Ok(found.entries)
    }

    /// Revokes a token by id. Needs an admin token.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is no such token.
    pub async fn revoke_token(&self, id: &str) -> Result<(), WorkError> {
        self.conn
            .send(
                Method::DELETE,
                &self.scoped(&format!("/tokens/{id}")),
                None::<&()>,
                Wait::Request,
                Subject::default(),
            )
            .await
            .map(|_| ())
    }
}

/// The contract version of a server and the protocol range it speaks, read without a token.
///
/// # Errors
/// [`WorkError::Unavailable`] when the server cannot be reached.
pub async fn server_version(base_url: &str) -> Result<Value, WorkError> {
    // The health route needs no token; a placeholder keeps one code path for the rules.
    let conn = Connection::new(base_url, "none", Timeouts::default())
        .map_err(|error| WorkError::Unavailable(error.to_string()))?;
    conn.json(
        Method::GET,
        "/v1/version",
        None::<&()>,
        Wait::Request,
        Subject::default(),
    )
    .await
}
