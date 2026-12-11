//! The chats with the project's agent (part CH1, D105): a chat is the thread of a ticket (D116).
//! Opening a chat creates a ticket that is not yet sent to work; every human message continues
//! the same ticket and queues a run. The thread, its cards and the agent state are read from the
//! orchestrator through the control port, and the domain events of its stream become the chat's
//! events (`chat.message`, `chat.agent_state`) of the daemon's own.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use fogon_core::chat::control::ControlApi;
use fogon_core::chat::domain::{
    Author, ChatMessage, Context, Key, MAX_SEND_TEXT, Raw, RemoteMessage, RemoteRole, Source,
    build, merge, message_content, random_submission_id, submission_id,
};
use fogon_core::factory::domain::Timestamp;
use fogon_core::metrics::domain::IssueRef;
use fogon_core::shared::domain::format_rfc3339;
use fogon_core::work::application::{
    CreateTicket, DomainEvent, PostMessage, TicketFilter, WorkError,
};
use fogon_core::work::domain::{
    Author as WorkAuthor, DomainError, EventKind, Message, Origin, Run, RunEvent, RunStatus,
    Ticket, TicketKey, TicketStatus,
};
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;

use crate::events::EventLog;
use crate::swap::Swap;

const NOTICES_MAX: usize = 200;
const NOTIFIED_MAX: usize = 1_000;
const CURSORS_MAX: usize = 1_024;
const SEEN_MAX: usize = 2_000;
/// How long a send's `Idempotency-Key` keeps its stored answer, and how many are kept.
const IDEMPOTENT_FOR: Duration = Duration::from_hours(24);
const IDEMPOTENT_MAX: usize = 1_000;
/// The messages of a thread one read holds, and the chats one list shows.
const THREAD_MAX: usize = 1_000;
const CHATS_MAX: u32 = 30;
/// The newest runs of a chat read for the skills the agent loaded.
const SKILL_RUNS: usize = 5;
/// The title of a chat before anything is said in it.
const NEW_CHAT: &str = "New chat";

/// What a chat route can answer besides a body.
#[derive(Debug)]
pub(crate) enum ChatFailure {
    /// The project is not one of the factory's.
    Unknown,
    /// `409 not_allowed`, with the fixed text to show.
    NotAllowed(String),
    /// `502 orchestrator_unavailable`.
    Unavailable,
    /// `400 invalid_query`.
    InvalidQuery,
    /// `404 not_found`: the project has no such chat.
    NoChat,
    /// `409 conflict`, with the fixed text to show.
    Conflict(String),
    /// `404 not_found`: the message a reply answers is not in the thread.
    NotFound(&'static str),
    /// `400 invalid_body`: the body is well formed but cannot be sent as it is.
    Invalid(&'static str),
}

/// Why a send's body or key is not valid.
pub(crate) enum SendInvalid {
    /// `400 invalid_body`.
    Body(&'static str),
    /// `400 invalid_comment`: the text is over its limit.
    Comment,
}

/// A valid `POST .../messages` body (`sendChatMessage`).
pub(crate) struct SendRequest {
    text: String,
    steer: bool,
    /// The message whose card this answers (`chat:<id>`).
    in_reply_to: Option<String>,
    /// The option chosen on that card.
    choice: Option<String>,
}

/// `^[a-z0-9-]{1,40}$`: an option id.
fn option_id(value: &str) -> bool {
    (1..=40).contains(&value.len())
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// `^chat:[A-Za-z0-9-]{1,64}$`.
fn reply_target(value: &str) -> bool {
    value.strip_prefix("chat:").is_some_and(idempotency_key)
}

impl SendRequest {
    /// Reads the body as the contract's schema says: only `text`, `in_reply_to`, `choice` and
    /// `steer`, at least one of them, and something to send (`text` or `choice`).
    pub(crate) fn parse(body: &[u8]) -> Result<Self, SendInvalid> {
        let bad = SendInvalid::Body("the body is not a valid message");
        let Ok(Value::Object(map)) = serde_json::from_slice::<Value>(body) else {
            return Err(bad);
        };
        if map.is_empty()
            || map
                .keys()
                .any(|k| !["text", "in_reply_to", "choice", "steer"].contains(&k.as_str()))
        {
            return Err(bad);
        }
        let text = match map.get("text") {
            None => None,
            Some(Value::String(text)) => Some(text.clone()),
            Some(_) => return Err(bad),
        };
        let steer = match map.get("steer") {
            None => false,
            Some(Value::Bool(steer)) => *steer,
            Some(_) => return Err(bad),
        };
        let in_reply_to = match map.get("in_reply_to") {
            None => None,
            Some(Value::String(id)) if reply_target(id) => Some(id.clone()),
            Some(_) => return Err(bad),
        };
        let choice = match map.get("choice") {
            None => None,
            Some(Value::String(id)) if option_id(id) => Some(id.clone()),
            Some(_) => return Err(bad),
        };
        if text
            .as_deref()
            .is_some_and(|t| t.chars().count() > MAX_SEND_TEXT)
        {
            return Err(SendInvalid::Comment);
        }
        let has_text = text.as_deref().is_some_and(|t| !t.trim().is_empty());
        if !has_text && choice.is_none() {
            return Err(bad);
        }
        // A choice is an option of some card.
        if choice.is_some() && in_reply_to.is_none() {
            return Err(SendInvalid::Body(
                "a choice answers a card: send in_reply_to too",
            ));
        }
        Ok(Self {
            text: text.unwrap_or_default(),
            steer,
            in_reply_to,
            choice,
        })
    }

    /// What a repeated `Idempotency-Key` must match: every field that makes the message.
    fn payload(&self) -> String {
        format!(
            "{}\u{0}{}\u{0}{}\u{0}{}",
            self.text,
            self.steer,
            self.in_reply_to.as_deref().unwrap_or_default(),
            self.choice.as_deref().unwrap_or_default()
        )
    }
}

/// The card of a message and the options it takes, for an answer.
struct CardRef {
    id: String,
    choices: Vec<String>,
}

impl CardRef {
    fn of(message: &ChatMessage) -> Option<Self> {
        message.card.as_ref().map(|card| Self {
            id: card.id().to_owned(),
            choices: card.choices().into_iter().map(str::to_owned).collect(),
        })
    }

    /// The `choice` is one of the card's options, or there is none.
    fn accepts(&self, choice: Option<&str>) -> bool {
        choice.is_none_or(|choice| self.choices.iter().any(|c| c == choice))
    }
}

/// Whether `key` is a valid `Idempotency-Key`: `^[A-Za-z0-9-]{1,64}$`.
pub(crate) fn idempotency_key(key: &str) -> bool {
    (1..=64).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// What a repeated `Idempotency-Key` answers: the payload it was first used with, and the body.
struct Stored {
    payload: String,
    body: Value,
    at: Instant,
}

/// Whether the agent is working on a chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AgentState {
    Thinking,
    Idle,
}

fn state_label(state: AgentState) -> &'static str {
    match state {
        AgentState::Thinking => "thinking",
        AgentState::Idle => "idle",
    }
}

struct Cursor {
    chat: String,
    /// The thread continues below this position, counted from its start.
    below: u32,
    upper: Option<Key>,
}

#[derive(Default)]
struct Shared {
    /// The notices of each project, with the card of each (`order_up`): every chat shows them.
    notices: HashMap<String, VecDeque<(ChatMessage, Value)>>,
    cursors: HashMap<String, Cursor>,
    cursor_order: VecDeque<String>,
    cursor_next: u64,
    notice_next: u64,
    notified: VecDeque<String>,
    /// The stored answers of sends, by (chat, `Idempotency-Key`), oldest first.
    sent: VecDeque<((String, String), Stored)>,
    /// The messages already announced, by chat.
    seen: HashMap<String, HashSet<String>>,
    seen_order: VecDeque<(String, String)>,
    /// The last agent state announced, by chat; absent until the first look (the baseline).
    states: HashMap<String, AgentState>,
    /// The first read of the work happened.
    baselined: bool,
}

/// The chat service of the daemon.
pub(crate) struct Chat {
    control: Arc<dyn ControlApi>,
    events: Arc<EventLog>,
    /// Each project of the factory with the name of its agent. Replaced when a project is added
    /// or removed.
    roster: Swap<Vec<(String, Option<String>)>>,
    shared: Mutex<Shared>,
    /// One send at a time: a retried key never races its first send.
    sending: AsyncMutex<()>,
}

fn read_header(block: &str) -> Result<Raw, ()> {
    fogon_yaml::read_header(block).map_err(|_| ())
}

fn chips_json(labels: &[String]) -> Value {
    Value::Array(labels.iter().map(|label| json!({"label": label})).collect())
}

/// The contract's `ChatMessage`: core's message with the time as text, chips as objects and, for
/// a notice, its card.
fn render(message: &ChatMessage, cards: &HashMap<&str, &Value>) -> Value {
    let mut value = serde_json::to_value(message).unwrap_or(Value::Null);
    value["at"] = format_rfc3339(message.at).map_or(Value::Null, Value::String);
    value["quick_actions"] = chips_json(&message.quick_actions);
    if let Some(card) = cards.get(message.id.as_str()) {
        value["card"] = (*card).clone();
    }
    value
}

/// One message of a ticket's thread as the chat reads it.
fn remote_of(message: &Message) -> RemoteMessage {
    RemoteMessage {
        id: message.id.to_string(),
        role: match message.author {
            WorkAuthor::Human => RemoteRole::User,
            WorkAuthor::Agent => RemoteRole::Assistant,
        },
        content: message.text.clone(),
        quick_actions: Vec::new(),
        failure_reason: None,
        created_at: message.created_at,
    }
}

/// The thread as the chat shows it: its messages read as cards and answers.
fn thread_of(messages: &[RemoteMessage]) -> Vec<ChatMessage> {
    let context = Context {
        agent_is_project_agent: true,
        newest_agent: None,
    };
    build(messages, &context, &read_header)
}

/// What the agent answered in a run: the last text it said, or why the run failed. `None` while
/// the run is in flight, or when it said nothing and did not fail.
fn reply_of(run: &Run, events: &[RunEvent]) -> Option<RemoteMessage> {
    if !run.status.is_final() {
        return None;
    }
    let said = events
        .iter()
        .rev()
        .find(|event| event.kind == EventKind::Text)
        .map(|event| event.payload.trim().to_owned());
    let failure = match run.status {
        RunStatus::Failed | RunStatus::Lost => Some(run.failure.as_ref().map_or_else(
            || "the run failed".to_owned(),
            |failure| failure.text.clone(),
        )),
        _ => None,
    };
    if said.is_none() && failure.is_none() {
        return None;
    }
    Some(RemoteMessage {
        id: format!("run:{}", run.id),
        role: RemoteRole::Assistant,
        content: said.unwrap_or_default(),
        quick_actions: Vec::new(),
        failure_reason: failure,
        created_at: run.finished_at.unwrap_or(run.queued_at),
    })
}

fn failure_of(error: &WorkError) -> ChatFailure {
    match error {
        WorkError::NotFound { .. } => ChatFailure::NoChat,
        WorkError::Domain(DomainError::TicketTransition { .. }) => {
            ChatFailure::Conflict("this chat is closed".to_owned())
        }
        WorkError::Domain(_) => ChatFailure::Invalid("the message cannot be sent as it is"),
        WorkError::Conflict(text) => {
            let _ = text;
            ChatFailure::Conflict(
                "this Idempotency-Key was already used for another message".to_owned(),
            )
        }
        _ => ChatFailure::Unavailable,
    }
}

impl Chat {
    pub(crate) fn new(
        control: Arc<dyn ControlApi>,
        events: Arc<EventLog>,
        roster: Vec<(String, Option<String>)>,
    ) -> Self {
        Self {
            control,
            events,
            roster: Swap::new(Arc::new(roster)),
            shared: Mutex::new(Shared::default()),
            sending: AsyncMutex::new(()),
        }
    }

    /// The roster after the factory changed: new projects can be opened, removed ones are unknown.
    pub(crate) fn reload(&self, roster: Vec<(String, Option<String>)>) {
        self.roster.set(Arc::new(roster));
    }

    /// Whether the chat of `project` can open: the factory has it and the orchestrator knows it.
    pub(crate) async fn can_open(&self, project: &str) -> Result<bool, ChatFailure> {
        if !self.roster.get().iter().any(|(name, _)| name == project) {
            return Ok(false);
        }
        let known = self
            .control
            .projects()
            .await
            .map_err(|_| ChatFailure::Unavailable)?;
        Ok(known.iter().any(|candidate| candidate.name == project))
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn known(&self, project: &str) -> Result<Option<String>, ChatFailure> {
        self.roster
            .get()
            .iter()
            .find(|(name, _)| name == project)
            .map(|(_, agent)| agent.clone())
            .ok_or(ChatFailure::Unknown)
    }

    /// The ticket that is the chat `chat` of `project`.
    async fn ticket_of(&self, project: &str, chat: &str) -> Result<Ticket, ChatFailure> {
        self.known(project)?;
        let key = chat.parse::<TicketKey>().map_err(|_| ChatFailure::NoChat)?;
        let ticket = self
            .control
            .ticket(&key)
            .await
            .map_err(|error| match error {
                WorkError::NotFound { .. } => ChatFailure::NoChat,
                _ => ChatFailure::Unavailable,
            })?;
        if ticket.project != project
            || ticket.origin != Origin::Chat
            || ticket.status == TicketStatus::Cancelled
        {
            return Err(ChatFailure::NoChat);
        }
        Ok(ticket)
    }

    async fn state_of(&self, ticket: &Ticket) -> Result<AgentState, ChatFailure> {
        let runs = self
            .control
            .runs(&ticket.key)
            .await
            .map_err(|_| ChatFailure::Unavailable)?;
        Ok(thinking(&runs))
    }

    /// The skills the agent loaded in the chat, the first loaded first: read from the `skill` its
    /// runtime names in a `tool_use` event.
    async fn perspectives(&self, ticket: &Ticket) -> Vec<String> {
        let Ok(runs) = self.control.runs(&ticket.key).await else {
            return Vec::new();
        };
        let mut skills: Vec<String> = Vec::new();
        for run in runs.iter().rev().take(SKILL_RUNS).rev() {
            let Ok(events) = self.control.run_events(&run.id, 0, 500).await else {
                continue;
            };
            for event in events
                .iter()
                .filter(|event| event.kind == EventKind::ToolUse)
            {
                let name = serde_json::from_str::<Value>(&event.payload)
                    .ok()
                    .and_then(|payload| payload.get("skill")?.as_str().map(str::to_owned));
                if let Some(name) = name
                    && fogon_core::perspective::domain::skill_name(&name).is_some()
                    && !skills.contains(&name)
                {
                    skills.push(name);
                }
            }
        }
        skills
    }

    /// The chat as the routes show it: its id, when it began, whether the agent is in a turn and
    /// the skills the agent loaded in it.
    async fn render_chat(&self, ticket: &Ticket) -> Result<Value, ChatFailure> {
        let state = self.state_of(ticket).await?;
        Ok(json!({
            "id": ticket.key.to_string(),
            "created_at": format_rfc3339(ticket.created_at),
            "agent_state": state_label(state),
            "perspectives": self.perspectives(ticket).await,
        }))
    }

    /// `GET /v1/chat/{project}`: the project's agent and its chats, the newest first.
    pub(crate) async fn get(&self, project: &str) -> Result<Value, ChatFailure> {
        let agent = self.known(project)?;
        let tickets = self
            .control
            .tickets(
                &TicketFilter {
                    project: Some(project.to_owned()),
                    status: None,
                },
                CHATS_MAX,
            )
            .await
            .map_err(|_| ChatFailure::Unavailable)?;
        let mut chats = Vec::new();
        for ticket in tickets.iter().filter(|ticket| {
            ticket.origin == Origin::Chat && ticket.status != TicketStatus::Cancelled
        }) {
            chats.push(self.render_chat(ticket).await?);
        }
        Ok(json!({"project": project, "agent": agent, "chats": chats}))
    }

    /// `GET /v1/chat/{project}/chats/{chat}`.
    pub(crate) async fn chat(&self, project: &str, chat: &str) -> Result<Value, ChatFailure> {
        let ticket = self.ticket_of(project, chat).await?;
        self.render_chat(&ticket).await
    }

    /// `POST /v1/chat/{project}/chats`: opens a new chat. Every call opens one: a ticket that
    /// waits in the backlog until the first message sends it to work.
    pub(crate) async fn create_chat(&self, project: &str) -> Result<Value, ChatFailure> {
        self.known(project)?;
        let posted = self
            .control
            .create_ticket(CreateTicket {
                project: project.to_owned(),
                title: NEW_CHAT.to_owned(),
                description: String::new(),
                origin: Origin::Chat,
                send_to_work: false,
            })
            .await
            .map_err(|error| match error {
                WorkError::NotFound { .. } => ChatFailure::NotAllowed(
                    "this project is not on the orchestrator yet".to_owned(),
                ),
                _ => ChatFailure::Unavailable,
            })?;
        self.render_chat(&posted.ticket).await
    }

    /// The answer stored for `key`, `Ok(None)` when it is new, or a conflict when the key was
    /// used with another payload.
    fn repeated(&self, chat: &str, key: &str, payload: &str) -> Result<Option<Value>, ChatFailure> {
        let mut shared = self.lock();
        shared
            .sent
            .retain(|(_, stored)| stored.at.elapsed() < IDEMPOTENT_FOR);
        let found = shared
            .sent
            .iter()
            .find(|((c, k), _)| c == chat && k == key)
            .map(|(_, stored)| stored);
        match found {
            None => Ok(None),
            Some(stored) if stored.payload == payload => Ok(Some(stored.body.clone())),
            Some(_) => Err(ChatFailure::Conflict(
                "this Idempotency-Key was already used for another message".to_owned(),
            )),
        }
    }

    fn remember_send(&self, chat: &str, key: &str, payload: String, body: &Value) {
        let mut shared = self.lock();
        shared.sent.push_back((
            (chat.to_owned(), key.to_owned()),
            Stored {
                payload,
                body: body.clone(),
                at: Instant::now(),
            },
        ));
        while shared.sent.len() > IDEMPOTENT_MAX {
            shared.sent.pop_front();
        }
    }

    /// Every message of the ticket's thread, oldest first: what the human said, and what the
    /// agent answered in each run that ended.
    async fn timeline(&self, key: &TicketKey) -> Result<Vec<RemoteMessage>, ChatFailure> {
        let mut all: Vec<Message> = Vec::new();
        loop {
            let after = all.last().map_or(0, |message| message.seq);
            let page = self
                .control
                .thread(key, after, 100)
                .await
                .map_err(|_| ChatFailure::Unavailable)?;
            let count = page.len();
            all.extend(page);
            if count < 100 || all.len() >= THREAD_MAX {
                break;
            }
        }
        let mut items: Vec<RemoteMessage> = all.iter().map(remote_of).collect();
        let runs = self
            .control
            .runs(key)
            .await
            .map_err(|_| ChatFailure::Unavailable)?;
        for run in runs.iter().filter(|run| run.status.is_final()) {
            if let Some(reply) = self.reply(run).await {
                items.push(reply);
            }
        }
        // Stable: what the human said keeps its order when two things share a millisecond.
        items.sort_by_key(|item| item.created_at);
        Ok(items)
    }

    async fn reply(&self, run: &Run) -> Option<RemoteMessage> {
        let events = self.control.run_events(&run.id, 0, 500).await.ok()?;
        reply_of(run, &events)
    }

    /// `POST /v1/chat/{project}/chats/{chat}/messages`: one human message to the chat's ticket.
    /// The `Idempotency-Key` becomes the `submission_id`; a repeated key with the same message
    /// answers what the first send answered.
    pub(crate) async fn send(
        &self,
        project: &str,
        chat: &str,
        request: SendRequest,
        key: Option<&str>,
    ) -> Result<Value, ChatFailure> {
        let _one_at_a_time = self.sending.lock().await;
        let payload = request.payload();
        if let Some(key) = key
            && let Some(body) = self.repeated(chat, key, &payload)?
        {
            return Ok(body);
        }
        let body = self.send_to_ticket(project, chat, &request, key).await?;
        if let Some(key) = key {
            self.remember_send(chat, key, payload, &body);
        }
        Ok(body)
    }

    async fn send_to_ticket(
        &self,
        project: &str,
        chat: &str,
        request: &SendRequest,
        key: Option<&str>,
    ) -> Result<Value, ChatFailure> {
        let ticket = self.ticket_of(project, chat).await?;
        let card = match request.in_reply_to.as_deref() {
            Some(wanted) => {
                let thread = thread_of(&self.timeline(&ticket.key).await?);
                let message = thread
                    .iter()
                    .find(|message| message.id == wanted)
                    .ok_or(ChatFailure::NotFound("no such message in the chat"))?;
                Some(
                    CardRef::of(message)
                        .ok_or(ChatFailure::Invalid("that message has no card to answer"))?,
                )
            }
            None => None,
        };
        if let Some(card) = &card
            && !card.accepts(request.choice.as_deref())
        {
            return Err(ChatFailure::Invalid(
                "the choice is not an option of the card",
            ));
        }
        let submission = if let Some(key) = key {
            submission_id(chat, key)
        } else {
            let mut bytes = [0_u8; 16];
            getrandom::fill(&mut bytes).map_err(|_| ChatFailure::Unavailable)?;
            random_submission_id(bytes)
        };
        // A plain message goes as it is; an answer to a card carries fogond's header.
        let content = match &card {
            Some(card) => message_content(
                &request.text,
                Some(card.id.as_str()),
                request.choice.as_deref(),
            ),
            None => request.text.clone(),
        };
        let posted = self
            .control
            .post_message(PostMessage {
                project: project.to_owned(),
                ticket: Some(ticket.key.clone()),
                text: content,
                submission_id: Some(submission),
                origin: Origin::Chat,
            })
            .await
            .map_err(|error| failure_of(&error))?;
        let mut message = thread_of(&[remote_of(&posted.message)])
            .into_iter()
            .next()
            .ok_or(ChatFailure::Unavailable)?;
        // The card was read just now: the answer points at it.
        message.in_reply_to.clone_from(&request.in_reply_to);
        let body = render(&message, &HashMap::new());
        self.sent(project, chat, &message, &body);
        Ok(body)
    }

    /// After a send: the human's message and `thinking` go out at once; the message the stream
    /// announces later is the same one and is not repeated.
    fn sent(&self, project: &str, chat: &str, message: &ChatMessage, body: &Value) {
        let mut events = Vec::new();
        {
            let mut shared = self.lock();
            if shared.mark_seen(chat, &message.id) {
                events.push((
                    "chat.message",
                    json!({"project": project, "chat": chat, "message": body}),
                ));
            }
            if shared.states.insert(chat.to_owned(), AgentState::Thinking)
                != Some(AgentState::Thinking)
            {
                events.push((
                    "chat.agent_state",
                    json!({"project": project, "chat": chat,
                        "agent_state": state_label(AgentState::Thinking)}),
                ));
            }
        }
        for (kind, data) in events {
            self.events.append(kind, &data);
        }
    }

    fn remember_cursor(&self, cursor: Cursor) -> String {
        let mut shared = self.lock();
        shared.cursor_next += 1;
        let id = format!("{}-c{}", self.events.epoch(), shared.cursor_next);
        shared.cursor_order.push_back(id.clone());
        shared.cursors.insert(id.clone(), cursor);
        while shared.cursor_order.len() > CURSORS_MAX {
            if let Some(old) = shared.cursor_order.pop_front() {
                shared.cursors.remove(&old);
            }
        }
        id
    }

    /// The position a cursor leads to, or `InvalidQuery`.
    fn open_cursor(&self, chat: &str, id: &str) -> Result<(u32, Option<Key>), ChatFailure> {
        let valid = id.split_once("-c").is_some_and(|(epoch, n)| {
            epoch.len() == 8
                && epoch
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                && (1..=19).contains(&n.len())
                && n.bytes().all(|b| b.is_ascii_digit())
        });
        let shared = self.lock();
        match shared.cursors.get(id) {
            Some(cursor) if valid && cursor.chat == chat => {
                Ok((cursor.below, cursor.upper.clone()))
            }
            _ => Err(ChatFailure::InvalidQuery),
        }
    }

    /// `GET /v1/chat/{project}/chats/{chat}/messages`.
    pub(crate) async fn messages(
        &self,
        project: &str,
        chat: &str,
        cursor: Option<&str>,
        limit: u8,
    ) -> Result<Value, ChatFailure> {
        let (below, upper) = match cursor {
            Some(id) => self.open_cursor(chat, id)?,
            None => (u32::MAX, None),
        };
        let ticket = self.ticket_of(project, chat).await?;
        let notices: Vec<(ChatMessage, Value)> = {
            let shared = self.lock();
            shared
                .notices
                .get(project)
                .map_or_default(|n| n.iter().cloned().collect())
        };
        let all = self.timeline(&ticket.key).await?;
        let end = all.len().min(usize::try_from(below).unwrap_or(usize::MAX));
        let start = end.saturating_sub(usize::from(limit));
        let has_older = start > 0;
        let thread = thread_of(&all[start..end]);
        let skeletons: Vec<ChatMessage> = notices.iter().map(|(m, _)| m.clone()).collect();
        let window = merge(thread, &skeletons, upper.as_ref(), has_older);
        let cards: HashMap<&str, &Value> = notices
            .iter()
            .map(|(m, card)| (m.id.as_str(), card))
            .collect();
        let next = window.lower.clone().map(|lower| {
            self.remember_cursor(Cursor {
                chat: chat.to_owned(),
                below: u32::try_from(start).unwrap_or(u32::MAX),
                upper: Some(lower),
            })
        });
        Ok(json!({
            "messages": window.items.iter().map(|m| render(m, &cards)).collect::<Vec<_>>(),
            "next_cursor": next,
        }))
    }

    /// An issue reached The Pass: one `order_up` notice per issue per daemon run.
    pub(crate) fn notice(&self, issue: &IssueRef, now: Timestamp) {
        let mut shared = self.lock();
        if shared.notified.contains(&issue.key) {
            return;
        }
        shared.notified.push_back(issue.key.clone());
        if shared.notified.len() > NOTIFIED_MAX {
            shared.notified.pop_front();
        }
        shared.notice_next += 1;
        let id = format!("fogond:{}-{}", self.events.epoch(), shared.notice_next);
        let message = ChatMessage {
            id,
            at: now.0,
            source: Source::Fogond,
            author: Author::Fogond,
            text: String::new(),
            card: None,
            card_error: None,
            quick_actions: Vec::new(),
            failure: None,
            in_reply_to: None,
            answer: None,
        };
        let card = json!({
            "type": "order_up",
            "issue": {"key": issue.key, "title": issue.title, "project": issue.project,
                "status": issue.status},
            "pr_count": 0,
        });
        let cards: HashMap<&str, &Value> = HashMap::from([(message.id.as_str(), &card)]);
        // A notice belongs to the project, not to a chat: the event names no chat.
        let data = json!({"project": issue.project, "message": render(&message, &cards)});
        let notices = shared.notices.entry(issue.project.clone()).or_default();
        notices.push_back((message, card));
        if notices.len() > NOTICES_MAX {
            notices.pop_front();
        }
        self.events.append("chat.message", &data);
    }

    /// A domain event of the stream: a message another client added to a chat ticket becomes
    /// `chat.message`.
    pub(crate) async fn on_domain(&self, event: &DomainEvent) {
        let DomainEvent::MessageAdded { ticket, seq } = event else {
            return;
        };
        let Ok(found) = self.control.ticket(ticket).await else {
            return;
        };
        if found.origin != Origin::Chat {
            return;
        }
        let Ok(messages) = self.control.thread(ticket, seq.saturating_sub(1), 5).await else {
            return;
        };
        let chat = ticket.to_string();
        let remote: Vec<RemoteMessage> = messages.iter().map(remote_of).collect();
        for message in thread_of(&remote) {
            let fresh = self.lock().mark_seen(&chat, &message.id);
            if fresh {
                self.events.append(
                    "chat.message",
                    &json!({"project": found.project, "chat": chat,
                        "message": render(&message, &HashMap::new())}),
                );
            }
        }
    }

    /// The chats of the last read of the work (each ticket with its runs): the agent state of
    /// each, and the answers of the runs that ended since the last read. The first read is the
    /// baseline: it announces nothing.
    pub(crate) async fn reconcile(&self, chats: &[(Ticket, Vec<Run>)]) {
        let mut events: Vec<(&'static str, Value)> = Vec::new();
        let baseline = !std::mem::replace(&mut self.lock().baselined, true);
        for (ticket, runs) in chats {
            let chat = ticket.key.to_string();
            let state = thinking(runs);
            for run in runs.iter().filter(|run| run.status.is_final()) {
                let fresh = self.lock().mark_seen(&chat, &format!("run:{}", run.id));
                if !fresh || baseline {
                    continue;
                }
                if let Some(reply) = self.reply(run).await
                    && let Some(message) = thread_of(&[reply]).into_iter().next()
                {
                    events.push((
                        "chat.message",
                        json!({"project": ticket.project, "chat": chat,
                            "message": render(&message, &HashMap::new())}),
                    ));
                }
            }
            let before = self.lock().states.insert(chat.clone(), state);
            if before.is_some_and(|before| before != state) {
                events.push((
                    "chat.agent_state",
                    json!({"project": ticket.project, "chat": chat,
                        "agent_state": state_label(state)}),
                ));
            }
        }
        for (kind, data) in events {
            self.events.append(kind, &data);
        }
    }
}

impl Shared {
    /// Remembers that `message` of `chat` was announced; `false` when it already was.
    fn mark_seen(&mut self, chat: &str, message: &str) -> bool {
        let fresh = self
            .seen
            .entry(chat.to_owned())
            .or_default()
            .insert(message.to_owned());
        if fresh {
            self.seen_order
                .push_back((chat.to_owned(), message.to_owned()));
            while self.seen_order.len() > SEEN_MAX {
                if let Some((old_chat, old)) = self.seen_order.pop_front()
                    && let Some(set) = self.seen.get_mut(&old_chat)
                {
                    set.remove(&old);
                }
            }
        }
        fresh
    }
}

/// Whether the agent is working: a run of the ticket is waiting, claimed or running.
pub(crate) fn thinking(runs: &[fogon_core::work::domain::Run]) -> AgentState {
    if runs.iter().any(|run| {
        matches!(
            run.status,
            RunStatus::Queued | RunStatus::Claimed | RunStatus::Running
        )
    }) {
        AgentState::Thinking
    } else {
        AgentState::Idle
    }
}
