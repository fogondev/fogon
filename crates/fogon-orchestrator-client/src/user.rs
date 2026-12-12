//! The user's side: the routes `fogond` and the CLI use. A plain client now; R5 puts it behind the
//! `ControlPlane` port of `fogond`.

use fogon_core::work::application::wire::{
    CreateRegistrationBody, CreateTicketBody, CreateTokenBody, CreateWorkspaceBody, MessageDto,
    MoveTicketBody, PostMessageBody, PostedDto, ProjectDto, ProjectStatsDto, RunDto, RuntimeDto,
    TicketDto, TokenDto, WorkspaceDto,
};
use fogon_core::work::application::{CreateTicket, PostMessage, Posted, WorkError};
use fogon_core::work::domain::{
    Message, Project, Run, RunEvent, RunId, Ticket, TicketKey, TicketStatus, WorkspaceName,
};
use reqwest::Method;
use serde::Deserialize;
use serde_json::Value;

use crate::config::ConfigError;
use crate::conn::{Connection, Subject, Timeouts, Wait};
use crate::stream::EventStream;

/// A client of the user routes (and, with an admin token, the token routes).
#[derive(Debug)]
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

#[derive(Deserialize)]
struct Projects {
    projects: Vec<ProjectDto>,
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
        self.send(
            Method::POST,
            "/v1/workspaces",
            &CreateWorkspaceBody {
                name: name.to_owned(),
            },
        )
        .await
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
        let body = CreateTicketBody {
            title: create.title.clone(),
            description: create.description.clone(),
            origin: Some(create.origin.as_str().to_owned()),
            send_to_work: create.send_to_work,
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
