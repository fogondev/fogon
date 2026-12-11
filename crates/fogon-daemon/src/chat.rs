//! The chats with the project's agent (part CH1, D105): a project has as many as were opened, each one
//! Multica chat session. The poller finds new messages, the state it keeps per chat (in memory only),
//! the thread the routes serve, the skills the agent loaded in each chat (its perspectives) and
//! fogond's `order_up` notices.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fogon_core::chat::application::{
    AgentState, ChatError, ChatPort, ChatSessionStore, Page, PageToken, SessionInfo, StoredSession,
};
use fogon_core::chat::domain::{
    Author, ChatMessage, Context, Key, MAX_SEND_TEXT, Raw, RemoteMessage, RemoteRole, Source,
    UNCHECKED, Verdict, build, judge, merge, message_content, random_submission_id, refusal,
    submission_id,
};
use fogon_core::factory::application::StateStore;
use fogon_core::factory::domain::{RemoteId, StateScope, Timestamp};
use fogon_core::metrics::domain::IssueRef;
use fogon_core::perspective::application::SkillStore;
use fogon_core::shared::domain::format_rfc3339;
use fogon_multica::MulticaOrchestrator;
use fogon_sqlite::SqliteStateStore;
use serde_json::{Value, json};
use tokio::sync::Mutex as AsyncMutex;
use tokio::time::{MissedTickBehavior, interval};

use crate::events::EventLog;
use crate::swap::Swap;

/// Messages asked of Multica per poll and the default page size.
const POLL_PAGE: u8 = 50;
/// Older pages a poll reads to catch up after a burst.
const CATCH_UP_PAGES: usize = 4;
/// How long a nudge keeps the fast poll.
const FAST_FOR: Duration = Duration::from_secs(60);
/// The fast poll's period.
const FAST_EVERY: Duration = Duration::from_secs(2);
const SEEN_MAX: usize = 500;
const NOTICES_MAX: usize = 200;
const NOTIFIED_MAX: usize = 1_000;
const CURSORS_MAX: usize = 1_024;
/// How long a send's `Idempotency-Key` keeps its stored answer, and how many are kept.
const IDEMPOTENT_FOR: Duration = Duration::from_hours(24);
const IDEMPOTENT_MAX: usize = 1_000;

/// What a chat route can answer besides a body.
pub(crate) enum ChatFailure {
    /// The project is not one of the factory's.
    Unknown,
    /// `409 not_allowed`, with the fixed text to show.
    NotAllowed(String),
    /// `502 orchestrator_unavailable`.
    Unavailable,
    /// `500`: the state could not be read.
    State,
    /// `400 invalid_query`.
    InvalidQuery,
    /// `404 not_found`: the project has no such chat.
    NoChat,
    /// `409 session_missing`: the chat's session is gone in the orchestrator.
    SessionMissing,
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

/// One chat's state, in memory, by the id of its session.
#[derive(Default)]
struct ChatState {
    /// Whether the poller found the session gone.
    gone: bool,
    /// Whether the baseline was taken (what is there when the poller first reads is not news).
    baselined: bool,
    /// A send before the baseline: the human's message id. The baseline that follows emits what
    /// came after that message (the reply), not swallow it.
    sent_before_baseline: Option<String>,
    seen: VecDeque<String>,
    seen_set: HashSet<String>,
    agent_state: Option<AgentState>,
    newest_agent: Option<String>,
    chips: Vec<String>,
    fast_until: Option<Instant>,
    last_poll: Option<Instant>,
    /// The skills the agent was last known to have loaded in this chat; `None` before the first
    /// read, whose skills are not news (a client reads them with the chat).
    skills: Option<Vec<String>>,
}

struct Cursor {
    chat: String,
    token: Option<PageToken>,
    lower: Option<Key>,
}

#[derive(Default)]
struct Shared {
    chats: HashMap<String, ChatState>,
    /// The notices of each project, with the card of each (`order_up`): every chat of the project
    /// shows them.
    notices: HashMap<String, VecDeque<(ChatMessage, Value)>>,
    /// The last verdict of the N3 guard; `None` before the first successful check.
    verdict: Option<Verdict>,
    /// The token's user from the last successful check.
    user: Option<String>,
    guard_at: Option<Instant>,
    sessions_at: Option<Instant>,
    /// The sessions of the last successful list, by id.
    alive: HashMap<String, SessionInfo>,
    cursors: HashMap<String, Cursor>,
    cursor_order: VecDeque<String>,
    cursor_next: u64,
    notice_next: u64,
    notified: VecDeque<String>,
    /// The stored answers of sends, by (chat, `Idempotency-Key`), oldest first.
    sent: VecDeque<((String, String), Stored)>,
}

/// The chat service of the daemon.
pub(crate) struct Chat {
    store: SqliteStateStore,
    port: Arc<MulticaOrchestrator>,
    scope: StateScope,
    events: Arc<EventLog>,
    /// Each project of the factory with the name of its agent. Replaced when a
    /// project is added or removed.
    roster: Swap<Vec<(String, Option<String>)>>,
    shared: Mutex<Shared>,
    create: AsyncMutex<()>,
    /// One send at a time: a retried key never races its first send.
    sending: AsyncMutex<()>,
}

fn due(last: Option<Instant>, every: Duration) -> bool {
    last.is_none_or(|at| at.elapsed() >= every)
}

fn read_header(block: &str) -> Result<Raw, ()> {
    fogon_yaml::read_header(block).map_err(|_| ())
}

fn state_label(state: AgentState) -> &'static str {
    match state {
        AgentState::Thinking => "thinking",
        AgentState::Idle => "idle",
    }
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

impl Chat {
    pub(crate) fn new(
        store: SqliteStateStore,
        port: Arc<MulticaOrchestrator>,
        scope: StateScope,
        events: Arc<EventLog>,
        roster: Vec<(String, Option<String>)>,
    ) -> Self {
        Self {
            store,
            port,
            scope,
            events,
            roster: Swap::new(Arc::new(roster)),
            shared: Mutex::new(Shared::default()),
            create: AsyncMutex::new(()),
            sending: AsyncMutex::new(()),
        }
    }

    /// The roster after the factory changed: new projects can be opened, removed ones are unknown.
    pub(crate) fn reload(&self, roster: Vec<(String, Option<String>)>) {
        self.roster.set(Arc::new(roster));
    }

    /// Whether the chat of `project` can open: it is synced and has its agent synced.
    pub(crate) async fn can_open(&self, project: &str) -> Result<bool, ChatFailure> {
        Ok(self.remote_ids(project).await?.is_some())
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The fixed text while the chat is refused (N3), `None` when it is allowed.
    pub(crate) fn refused(&self) -> Option<String> {
        match &self.lock().verdict {
            None => Some(UNCHECKED.to_owned()),
            Some(verdict) => refusal(verdict),
        }
    }

    fn guard(&self, project: &str) -> Result<(), ChatFailure> {
        if !self.roster.get().iter().any(|(name, _)| name == project) {
            return Err(ChatFailure::Unknown);
        }
        self.refused()
            .map_or(Ok(()), |text| Err(ChatFailure::NotAllowed(text)))
    }

    /// The ids of the project's agent (its own) and of
    /// the project, when both are synced.
    async fn remote_ids(&self, project: &str) -> Result<Option<(RemoteId, RemoteId)>, ChatFailure> {
        let Some(agent_name) = self
            .roster
            .get()
            .iter()
            .find(|(name, _)| name == project)
            .and_then(|(_, agent)| agent.clone())
        else {
            return Ok(None);
        };
        let agents = self
            .store
            .agents(&self.scope)
            .await
            .map_err(|_| ChatFailure::State)?;
        let projects = self
            .store
            .projects(&self.scope)
            .await
            .map_err(|_| ChatFailure::State)?;
        // The project's own agent (D105).
        let agent = agents.iter().find(|a| {
            a.name.as_str() == agent_name
                && a.project.as_ref().is_some_and(|p| p.as_str() == project)
        });
        let project = projects.iter().find(|p| p.name.as_str() == project);
        Ok(agent
            .zip(project)
            .map(|(a, p)| (a.remote_id.clone(), p.remote_id.clone())))
    }

    /// The sessions stored for `project`, oldest first.
    async fn stored_of(&self, project: &str) -> Result<Vec<StoredSession>, ChatFailure> {
        let all = self
            .store
            .chat_sessions(&self.scope)
            .await
            .map_err(|_| ChatFailure::State)?;
        Ok(all.into_iter().filter(|s| s.project == project).collect())
    }

    /// The chat `chat` of `project`, gone or not; `NoChat` when the project has none by that id.
    async fn stored(&self, project: &str, chat: &str) -> Result<StoredSession, ChatFailure> {
        self.stored_of(project)
            .await?
            .into_iter()
            .find(|s| s.session.as_str() == chat)
            .ok_or(ChatFailure::NoChat)
    }

    fn is_gone(&self, session: &StoredSession) -> bool {
        self.lock()
            .chats
            .get(session.session.as_str())
            .is_some_and(|c| c.gone)
    }

    /// The chat as the routes show it: its id, when it began, whether the agent is in a turn and
    /// the skills the agent loaded in it.
    async fn render_chat(&self, session: &StoredSession) -> Result<Value, ChatFailure> {
        let state = self
            .lock()
            .chats
            .get(session.session.as_str())
            .and_then(|c| c.agent_state)
            .unwrap_or(AgentState::Idle);
        let perspectives = self
            .store
            .chat_skills(&self.scope, &session.session)
            .await
            .map_err(|_| ChatFailure::State)?;
        Ok(json!({
            "id": session.session.as_str(),
            "created_at": format_rfc3339(session.created_at),
            "agent_state": state_label(state),
            "perspectives": perspectives,
        }))
    }

    /// `GET /v1/chat/{project}`: the project's agent and its live chats, the newest first. No
    /// upstream call.
    pub(crate) async fn get(&self, project: &str) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let agent = self
            .roster
            .get()
            .iter()
            .find(|(n, _)| n == project)
            .and_then(|(_, a)| a.clone());
        let mut chats = Vec::new();
        for session in self.stored_of(project).await?.iter().rev() {
            if !self.is_gone(session) {
                chats.push(self.render_chat(session).await?);
            }
        }
        Ok(json!({"project": project, "agent": agent, "chats": chats}))
    }

    /// `GET /v1/chat/{project}/chats/{chat}`.
    pub(crate) async fn chat(&self, project: &str, chat: &str) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let session = self.stored(project, chat).await?;
        if self.is_gone(&session) {
            return Err(ChatFailure::SessionMissing);
        }
        self.render_chat(&session).await
    }

    /// `POST /v1/chat/{project}/chats`: opens a new chat with the project's agent. Every call
    /// opens one; concurrent calls open one each.
    pub(crate) async fn create_chat(&self, project: &str) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let _one_at_a_time = self.create.lock().await;
        let Some((agent, remote_project)) = self.remote_ids(project).await? else {
            return Err(ChatFailure::NotAllowed(
                "this project has no agent synced to the orchestrator yet".to_owned(),
            ));
        };
        let opened = self.stored_of(project).await?.len();
        let title = if opened == 0 {
            format!("Fogón · {project}")
        } else {
            format!("Fogón · {project} · {}", opened + 1)
        };
        let created = self
            .port
            .create_session(&agent, &title, &remote_project)
            .await
            .map_err(|error| match error {
                ChatError::Rejected => ChatFailure::NotAllowed(
                    "the orchestrator refused to create the chat session".to_owned(),
                ),
                _ => ChatFailure::Unavailable,
            })?;
        let user = self.lock().user.clone();
        if created.creator.is_none() || created.creator != user {
            return Err(ChatFailure::NotAllowed(
                "the chat session was not created by your Multica user".to_owned(),
            ));
        }
        let stored = StoredSession {
            project: project.to_owned(),
            session: created.id,
            agent: created.agent,
            created_at: created.created_at,
        };
        self.store
            .put_chat_session(&self.scope, &stored)
            .await
            .map_err(|_| ChatFailure::State)?;
        self.nudge(stored.session.as_str());
        self.render_chat(&stored).await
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

    /// `POST /v1/chat/{project}/chats/{chat}/messages`: one human message to the chat's session.
    /// The `Idempotency-Key` becomes the `submission_id` (a UUID that is a function of it); a
    /// repeated key with the same message answers what the first send answered.
    pub(crate) async fn send(
        &self,
        project: &str,
        chat: &str,
        request: SendRequest,
        key: Option<&str>,
    ) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let _one_at_a_time = self.sending.lock().await;
        let payload = request.payload();
        if let Some(key) = key
            && let Some(body) = self.repeated(chat, key, &payload)?
        {
            return Ok(body);
        }
        let body = self.send_to_session(project, chat, &request, key).await?;
        if let Some(key) = key {
            self.remember_send(chat, key, payload, &body);
        }
        Ok(body)
    }

    /// The message of the session that `wanted` names, when the newest pages hold it: the card it
    /// carries and the options that card takes.
    async fn chat_card(
        &self,
        project: &str,
        session: &StoredSession,
        wanted: &str,
    ) -> Result<CardRef, ChatFailure> {
        let agent_is_project_agent = self.agent_is_project_agent(project, session).await?;
        let mut token: Option<PageToken> = None;
        for number in 0..=CATCH_UP_PAGES {
            let page = self
                .port
                .messages_page(&session.session, token.as_ref(), 100)
                .await
                .map_err(|error| match error {
                    ChatError::SessionGone => {
                        self.mark_gone(session);
                        ChatFailure::SessionMissing
                    }
                    _ => ChatFailure::Unavailable,
                })?;
            let thread = self.thread(session, &page, agent_is_project_agent, number == 0);
            if let Some(message) = thread.iter().find(|m| m.id == wanted) {
                return CardRef::of(message)
                    .ok_or(ChatFailure::Invalid("that message has no card to answer"));
            }
            match page.older {
                Some(older) => token = Some(older),
                None => break,
            }
        }
        Err(ChatFailure::NotFound("no such message in the chat"))
    }

    /// A human message (or the answer to a card of the session) to the chat's session.
    async fn send_to_session(
        &self,
        project: &str,
        chat: &str,
        request: &SendRequest,
        key: Option<&str>,
    ) -> Result<Value, ChatFailure> {
        let session = self.stored(project, chat).await?;
        if self.is_gone(&session) {
            return Err(ChatFailure::SessionMissing);
        }
        let card = match request.in_reply_to.as_deref() {
            Some(wanted) => Some(self.chat_card(project, &session, wanted).await?),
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
            getrandom::fill(&mut bytes).map_err(|_| ChatFailure::State)?;
            random_submission_id(bytes)
        };
        let content = message_content(
            &request.text,
            card.as_ref().map(|c| c.id.as_str()),
            request.choice.as_deref(),
        );
        let accepted = self
            .port
            .send(&session.session, &content, request.steer, &submission)
            .await
            .map_err(|error| match error {
                ChatError::SessionGone => {
                    self.mark_gone(&session);
                    ChatFailure::SessionMissing
                }
                ChatError::Conflict => ChatFailure::Conflict(
                    "the orchestrator did not accept the message (the chat is archived or has \
                     no runtime, or this Idempotency-Key was used for another message)"
                        .to_owned(),
                ),
                ChatError::Rejected => {
                    ChatFailure::NotAllowed("the orchestrator refused the message".to_owned())
                }
                _ => ChatFailure::Unavailable,
            })?;
        // The turn that answers this message is a turn of this chat: the skills it loads are the
        // chat's perspectives. A failed write only loses that link for this turn.
        if let Some(task) = &accepted.task {
            let _ = self
                .store
                .bind_chat_task(&self.scope, &session.session, task)
                .await;
        }
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or_default();
        let remote = RemoteMessage {
            id: accepted.message.as_str().to_owned(),
            role: RemoteRole::User,
            content,
            quick_actions: Vec::new(),
            failure_reason: None,
            created_at: now,
        };
        let own = Context {
            agent_is_project_agent: false,
            newest_agent: None,
        };
        let built = build(&[remote], &own, &read_header);
        let mut message = built.into_iter().next().ok_or(ChatFailure::State)?;
        // The card was read just now: the answer points at it even before the poller resolves it.
        message.in_reply_to.clone_from(&request.in_reply_to);
        let body = render(&message, &HashMap::new());
        self.sent(&session, &message, &body);
        Ok(body)
    }

    /// After a send: the human's message and `thinking` go out at once (the poller finds the same
    /// message later and does not repeat it) and the poller turns fast.
    fn sent(&self, session: &StoredSession, message: &ChatMessage, body: &Value) {
        let mut shared = self.lock();
        let name = session.project.clone();
        let sid = session.session.as_str().to_owned();
        let chat = shared.chats.entry(sid.clone()).or_default();
        chat.fast_until = Some(Instant::now() + FAST_FOR);
        let known = chat.baselined;
        if !known {
            chat.sent_before_baseline = Some(message.id.clone());
        }
        let mut events = Vec::new();
        if !known {
            events.push((
                "chat.message",
                json!({"project": name, "chat": sid, "message": body}),
            ));
        }
        if known && chat.seen_set.insert(message.id.clone()) {
            chat.seen.push_back(message.id.clone());
            while chat.seen.len() > SEEN_MAX {
                if let Some(old) = chat.seen.pop_front() {
                    chat.seen_set.remove(&old);
                }
            }
            events.push((
                "chat.message",
                json!({"project": name, "chat": sid, "message": body}),
            ));
        }
        if chat.agent_state != Some(AgentState::Thinking) || !known {
            events.push((
                "chat.agent_state",
                json!({"project": name, "chat": sid,
                    "agent_state": state_label(AgentState::Thinking)}),
            ));
        }
        chat.agent_state = Some(AgentState::Thinking);
        for (kind, data) in events {
            self.events.append(kind, &data);
        }
    }

    /// Keeps the poller fast for the next minute on the chat with session `session`.
    pub(crate) fn nudge(&self, session: &str) {
        self.lock()
            .chats
            .entry(session.to_owned())
            .or_default()
            .fast_until = Some(Instant::now() + FAST_FOR);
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

    /// The window a cursor leads to, or `InvalidQuery`.
    fn open_cursor(
        &self,
        chat: &str,
        id: &str,
    ) -> Result<(Option<PageToken>, Option<Key>), ChatFailure> {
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
                Ok((cursor.token.clone(), cursor.lower.clone()))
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
        self.guard(project)?;
        let (token, upper) = match cursor {
            Some(id) => self.open_cursor(chat, id)?,
            None => (None, None),
        };
        let session = self.stored(project, chat).await?;
        let notices: Vec<(ChatMessage, Value)> = {
            let shared = self.lock();
            shared
                .notices
                .get(project)
                .map_or_default(|n| n.iter().cloned().collect())
        };
        if self.is_gone(&session) {
            return Err(ChatFailure::SessionMissing);
        }
        let page = match self
            .port
            .messages_page(&session.session, token.as_ref(), limit)
            .await
        {
            Ok(page) => page,
            Err(ChatError::SessionGone) => {
                self.mark_gone(&session);
                return Err(ChatFailure::SessionMissing);
            }
            Err(_) => return Err(ChatFailure::Unavailable),
        };
        let agent_is_project_agent = self.agent_is_project_agent(project, &session).await?;
        let thread = self.thread(&session, &page, agent_is_project_agent, cursor.is_none());
        let older = page.older;
        let skeletons: Vec<ChatMessage> = notices.iter().map(|(m, _)| m.clone()).collect();
        let window = merge(thread, &skeletons, upper.as_ref(), older.is_some());
        let cards: HashMap<&str, &Value> = notices
            .iter()
            .map(|(m, card)| (m.id.as_str(), card))
            .collect();
        let next = window.lower.clone().map(|lower| {
            self.remember_cursor(Cursor {
                chat: chat.to_owned(),
                token: older,
                lower: Some(lower),
            })
        });
        Ok(json!({
            "messages": window.items.iter().map(|m| render(m, &cards)).collect::<Vec<_>>(),
            "next_cursor": next,
        }))
    }

    /// Whether the session's agent is the project's current agent.
    async fn agent_is_project_agent(
        &self,
        project: &str,
        session: &StoredSession,
    ) -> Result<bool, ChatFailure> {
        let current = self.remote_ids(project).await?.map(|(agent, _)| agent);
        let session_agent = self
            .lock()
            .alive
            .get(session.session.as_str())
            .map_or_else(|| session.agent.clone(), |info| info.agent.clone());
        Ok(current == Some(session_agent))
    }

    /// The messages of a Multica page as the thread shows them. `first` marks the newest page,
    /// where the newest agent reply is the one on the page when none is known yet.
    fn thread(
        &self,
        session: &StoredSession,
        page: &Page,
        agent_is_project_agent: bool,
        first: bool,
    ) -> Vec<ChatMessage> {
        let known = self
            .lock()
            .chats
            .get(session.session.as_str())
            .and_then(|c| c.newest_agent.clone());
        let on_page = first
            .then(|| {
                page.messages
                    .iter()
                    .rev()
                    .find(|m| m.role == RemoteRole::Assistant)
            })
            .flatten()
            .map(|m| m.id.clone());
        let newest = known.or(on_page);
        let context = Context {
            agent_is_project_agent,
            newest_agent: newest.as_deref(),
        };
        build(&page.messages, &context, &read_header)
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

    /// Polls now and then, until the task is dropped.
    pub(crate) async fn run(self: Arc<Self>, every: Duration) {
        let mut ticks = interval(FAST_EVERY);
        ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            ticks.tick().await;
            self.tick(every).await;
        }
    }

    async fn tick(&self, every: Duration) {
        let guard_due = due(self.lock().guard_at, every);
        if guard_due {
            self.check_guard().await;
        }
        if self.refused().is_some() {
            return;
        }
        if due(self.lock().sessions_at, every) {
            self.refresh_sessions().await;
        }
        let Ok(stored) = self.store.chat_sessions(&self.scope).await else {
            return;
        };
        for session in stored {
            let (fast, last) = {
                let shared = self.lock();
                let c = shared.chats.get(session.session.as_str());
                let fast = c.is_some_and(|c| {
                    c.agent_state == Some(AgentState::Thinking)
                        || c.fast_until.is_some_and(|until| Instant::now() < until)
                });
                (fast, c.and_then(|c| c.last_poll))
            };
            if !self.is_gone(&session) && (fast || due(last, every)) {
                self.poll(&session).await;
            }
        }
    }

    /// Reads the workspace for the N3 guard. A failed read keeps the last verdict.
    async fn check_guard(&self) {
        self.lock().guard_at = Some(Instant::now());
        let Ok(seen) = self.port.workspace_runtimes().await else {
            return;
        };
        let verdict = judge(&seen.current_user, &seen.runtime_owners, &seen.agents);
        let mut shared = self.lock();
        let resumed =
            matches!(verdict, Verdict::Safe) && !matches!(shared.verdict, Some(Verdict::Safe));
        if resumed {
            // The chat resumes with a new baseline: what arrived meanwhile is not emitted.
            for chat in shared.chats.values_mut() {
                chat.baselined = false;
            }
        }
        shared.user = Some(seen.current_user);
        shared.verdict = Some(verdict);
    }

    /// Marks the stored sessions Multica no longer lists as active.
    async fn refresh_sessions(&self) {
        self.lock().sessions_at = Some(Instant::now());
        let Ok(listed) = self.port.sessions().await else {
            return;
        };
        let Ok(stored) = self.store.chat_sessions(&self.scope).await else {
            return;
        };
        let mut shared = self.lock();
        shared.alive = listed
            .iter()
            .map(|s| (s.id.as_str().to_owned(), s.clone()))
            .collect();
        for session in stored {
            let active = shared
                .alive
                .get(session.session.as_str())
                .is_some_and(|s| s.active);
            if !active {
                shared
                    .chats
                    .entry(session.session.as_str().to_owned())
                    .or_default()
                    .gone = true;
            }
        }
    }

    /// The newest page and, until one holds a message already seen, the older ones.
    async fn catch_up(&self, session: &StoredSession, first: Page) -> Vec<Page> {
        let sid = session.session.as_str();
        let mut pages = vec![first];
        let snapshot = self
            .lock()
            .chats
            .get(sid)
            .map_or_default(|c| c.seen_set.clone());
        while pages.len() <= CATCH_UP_PAGES {
            let Some(last) = pages.last() else { break };
            let caught_up = last
                .messages
                .iter()
                .any(|m| snapshot.contains(&format!("chat:{}", m.id)));
            let Some(token) = last
                .older
                .clone()
                .filter(|_| !caught_up && !snapshot.is_empty())
            else {
                break;
            };
            match self
                .port
                .messages_page(&session.session, Some(&token), POLL_PAGE)
                .await
            {
                Ok(page) => pages.push(page),
                Err(_) => break,
            }
        }
        pages
    }

    async fn poll(&self, session: &StoredSession) {
        let sid = session.session.as_str();
        self.lock()
            .chats
            .entry(sid.to_owned())
            .or_default()
            .last_poll = Some(Instant::now());
        let (task, page) = (
            self.port.pending_task(&session.session).await,
            self.port
                .messages_page(&session.session, None, POLL_PAGE)
                .await,
        );
        let (Ok(pending), Ok(first)) = (task.clone(), page) else {
            if matches!(task, Err(ChatError::SessionGone)) {
                self.mark_gone(session);
            }
            return;
        };
        if let Some(task) = &pending.task {
            let _ = self
                .store
                .bind_chat_task(&self.scope, &session.session, task)
                .await;
        }
        let pages = self.catch_up(session, first).await;
        let messages: Vec<_> = pages
            .iter()
            .rev()
            .flat_map(|p| p.messages.iter().cloned())
            .collect();
        let combined = Page {
            messages,
            older: None,
        };
        let agent_is_project_agent = self
            .agent_is_project_agent(&session.project, session)
            .await
            .unwrap_or(false);
        let newest = combined
            .messages
            .iter()
            .rev()
            .find(|m| m.role == RemoteRole::Assistant)
            .map(|m| m.id.clone());
        let context = Context {
            agent_is_project_agent,
            newest_agent: newest.as_deref(),
        };
        let thread = build(&combined.messages, &context, &read_header);
        self.publish(
            session,
            pending.state,
            &thread,
            newest.map(|id| format!("chat:{id}")),
        );
        self.publish_perspectives(session).await;
    }

    /// Emits `chat.perspective` for each skill the agent loaded in this chat since the last read.
    /// The first read of a chat is the baseline: it emits nothing.
    async fn publish_perspectives(&self, session: &StoredSession) {
        let Ok(now) = self.store.chat_skills(&self.scope, &session.session).await else {
            return;
        };
        let mut shared = self.lock();
        let chat = shared
            .chats
            .entry(session.session.as_str().to_owned())
            .or_default();
        let known = chat.skills.replace(now.clone());
        let Some(known) = known else { return };
        for skill in now.iter().filter(|skill| !known.contains(skill)) {
            self.events.append(
                "chat.perspective",
                &json!({"project": session.project, "chat": session.session.as_str(),
                    "skill": skill}),
            );
        }
    }

    fn mark_gone(&self, session: &StoredSession) {
        self.lock()
            .chats
            .entry(session.session.as_str().to_owned())
            .or_default()
            .gone = true;
    }

    /// Emits what is new: the baseline emits nothing.
    fn publish(
        &self,
        session: &StoredSession,
        state: AgentState,
        thread: &[ChatMessage],
        newest: Option<String>,
    ) {
        let mut shared = self.lock();
        let name = session.project.clone();
        let sid = session.session.as_str().to_owned();
        let mut sent = Vec::new();
        let chat = shared.chats.entry(sid.clone()).or_default();
        let baseline = !chat.baselined;
        let chips = newest
            .as_ref()
            .and_then(|id| thread.iter().find(|m| &m.id == id))
            .map_or_default(|m| m.quick_actions.clone());
        // A send that came before this baseline: what follows the human's message is new.
        let after = match chat.sent_before_baseline.take() {
            Some(id) if baseline => thread.iter().position(|m| m.id == id),
            Some(other) => {
                chat.sent_before_baseline = Some(other);
                None
            }
            None => None,
        };
        if baseline {
            chat.baselined = true;
            chat.seen.clear();
            chat.seen_set.clear();
        }
        for (index, message) in thread.iter().enumerate() {
            if chat.seen_set.contains(&message.id) {
                continue;
            }
            chat.seen_set.insert(message.id.clone());
            chat.seen.push_back(message.id.clone());
            if !baseline || after.is_some_and(|at| index > at) {
                sent.push((
                    "chat.message",
                    json!({"project": name, "chat": sid,
                    "message": render(message, &HashMap::new())}),
                ));
            }
        }
        while chat.seen.len() > SEEN_MAX {
            if let Some(old) = chat.seen.pop_front() {
                chat.seen_set.remove(&old);
            }
        }
        if (!baseline || after.is_some()) && chat.agent_state != Some(state) {
            sent.push((
                "chat.agent_state",
                json!({"project": name, "chat": sid, "agent_state": state_label(state)}),
            ));
        }
        let same_message = chat.newest_agent == newest;
        if !baseline
            && same_message
            && chat.chips != chips
            && let Some(id) = &newest
        {
            sent.push((
                "chat.quick_actions",
                json!({"project": name, "chat": sid, "message_id": id,
                "quick_actions": chips_json(&chips)}),
            ));
        }
        chat.agent_state = Some(state);
        chat.newest_agent = newest;
        chat.chips = chips;
        for (kind, data) in sent {
            self.events.append(kind, &data);
        }
    }
}
