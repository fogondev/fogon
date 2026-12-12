//! The user's side: the routes `fogond` and the CLI use. A plain client now; R5 puts it behind the
//! `ControlPlane` port of `fogond`.

use fogon_core::work::application::wire::{
    CreateRegistrationBody, CreateTicketBody, CreateTokenBody, MessageDto, MoveTicketBody,
    PostMessageBody, PostedDto, ProjectDto, ProjectStatsDto, RunDto, RuntimeDto, TicketDto,
    TokenDto,
};
use fogon_core::work::application::{CreateTicket, PostMessage, Posted, WorkError};
use fogon_core::work::domain::{
    Message, Project, Run, RunEvent, RunId, Ticket, TicketKey, TicketStatus,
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
        })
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
        let found: Projects = self.get("/v1/projects").await?;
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
                &format!("/v1/projects/{}", project.name),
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
        let found: Runtimes = self.get("/v1/runtimes").await?;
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
                &format!("/v1/projects/{}/tickets", create.project),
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
            Some(key) => format!("/v1/tickets/{key}/messages"),
            None => format!("/v1/projects/{}/messages", post.project),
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
        let mut path = format!("/v1/projects/{project}/tickets?limit={limit}");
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
        let dto: TicketDto = self.get(&format!("/v1/tickets/{key}")).await?;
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
                &format!("/v1/tickets/{key}"),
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
                &format!("/v1/tickets/{key}/cancel"),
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
            .get(&format!(
                "/v1/tickets/{key}/messages?after={after}&limit={limit}"
            ))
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
        let found: Runs = self.get(&format!("/v1/tickets/{key}/runs")).await?;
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
            .get(&format!(
                "/v1/runs/{run}/events?after={after}&limit={limit}"
            ))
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
        let found: Stats = self.get("/v1/stats").await?;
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
                "/v1/events",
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
            "/v1/tokens",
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
            "/v1/runtimes/tokens",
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
                &format!("/v1/runtimes/{runtime}"),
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
                &format!("/v1/tokens/{id}"),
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
