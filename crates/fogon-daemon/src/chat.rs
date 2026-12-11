//! The chat with the Chief of Staff (part CH1): the poller that finds new messages, the state it
//! keeps per project (in memory only), the thread the routes serve and fogond's `order_up` notices.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fogon_core::chat::application::{
    ChatError, ChatPort, ChatSessionStore, CosState, IssueNotes, Page, PageToken, SessionInfo,
    StoredSession,
};
use fogon_core::chat::domain::{
    Answer, Author, ChatMessage, Context, IssueNote, Key, MAX_SEND_TEXT, NoteBy, NoteInput, Raw,
    RemoteMessage, RemoteRole, Source, UNCHECKED, Verdict, build, human_reply, issue_notes, judge,
    merge, message_content, random_submission_id, refusal, submission_id,
};
use fogon_core::factory::application::{OrchestratorError, StateStore};
use fogon_core::factory::domain::{RemoteId, Role, StateScope, Timestamp};
use fogon_core::metrics::application::MetricsStore;
use fogon_core::metrics::domain::{IssueRef, Snapshot};
use fogon_core::shared::domain::format_rfc3339;
use fogon_core::workflow::domain::AuthorKind;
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
/// Issues whose comments one collector cycle reads for notes, and the notes kept per issue.
const SCAN_READS: usize = 20;
const NOTES_PER_ISSUE: usize = 50;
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
    /// `409 session_missing`: the project has no live chat session.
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
    /// The message whose card this answers (`chat:<id>` or `issue:<id>`).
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

/// `^(chat|issue):[A-Za-z0-9-]{1,64}$`.
fn reply_target(value: &str) -> bool {
    value
        .strip_prefix("chat:")
        .or_else(|| value.strip_prefix("issue:"))
        .is_some_and(idempotency_key)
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
        // A choice is an option of some card, and `steer` redirects a session turn: neither
        // means anything to a comment on an issue.
        if choice.is_some() && in_reply_to.is_none() {
            return Err(SendInvalid::Body(
                "a choice answers a card: send in_reply_to too",
            ));
        }
        if steer
            && in_reply_to
                .as_deref()
                .is_some_and(|id| id.starts_with("issue:"))
        {
            return Err(SendInvalid::Body("steer is for messages to the session"));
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

    /// The `issue:` message this answers, when it answers one.
    fn issue_target(&self) -> Option<&str> {
        self.in_reply_to
            .as_deref()
            .filter(|id| id.starts_with("issue:"))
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

/// The notes of one issue as the last read left them (part CH4).
struct Scanned {
    /// The issue's markers at that read: a change means its comments are read again.
    mark: (i64, i64),
    issue: RemoteId,
    note: IssueNote,
    notes: Vec<ChatMessage>,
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

/// The project's chat state, in memory.
#[derive(Default)]
struct Project {
    /// The session id the poller last found gone.
    gone: Option<String>,
    /// The session the baseline was taken for.
    baselined_for: Option<String>,
    /// A send on a session without a baseline yet: the session and the human's message id. The
    /// baseline that follows emits what came after that message (the reply), not swallow it.
    sent_before_baseline: Option<(String, String)>,
    seen: VecDeque<String>,
    seen_set: HashSet<String>,
    cos_state: Option<CosState>,
    newest_cos: Option<String>,
    chips: Vec<String>,
    fast_until: Option<Instant>,
    last_poll: Option<Instant>,
    /// The notices, with the card of each (`order_up`).
    notices: VecDeque<(ChatMessage, Value)>,
    /// The Chief of Staff's notes on the project's issues, by the issue's orchestrator id.
    scanned: HashMap<String, Scanned>,
}

struct Cursor {
    project: String,
    token: Option<PageToken>,
    lower: Option<Key>,
}

#[derive(Default)]
struct Shared {
    projects: HashMap<String, Project>,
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
    /// The issues present when the notes were first read: their notes are the baseline and are
    /// not emitted. `None` before that first read.
    scan_pending: Option<HashSet<String>>,
    /// The stored answers of sends, by (project, `Idempotency-Key`), oldest first.
    sent: VecDeque<((String, String), Stored)>,
}

/// The chat service of the daemon.
pub(crate) struct Chat {
    store: SqliteStateStore,
    port: Arc<MulticaOrchestrator>,
    scope: StateScope,
    events: Arc<EventLog>,
    /// Each project of the factory with the name of its Chief of Staff agent. Replaced when a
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

fn cos_label(state: CosState) -> &'static str {
    match state {
        CosState::Thinking => "thinking",
        CosState::Idle => "idle",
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

    /// Whether the chat of `project` can open: it is synced and has a Chief of Staff synced.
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

    /// The ids of the project's agent (its own, or the Chief of Staff of the old brigade) and of
    /// the project, when both are synced.
    async fn remote_ids(&self, project: &str) -> Result<Option<(RemoteId, RemoteId)>, ChatFailure> {
        let Some(cos) = self
            .roster
            .get()
            .iter()
            .find(|(name, _)| name == project)
            .and_then(|(_, cos)| cos.clone())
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
        // The project's own agent (D105), or the Chief of Staff of a project on the old brigade.
        let agent = agents.iter().find(|a| {
            a.name.as_str() == cos
                && (a.project.as_ref().is_some_and(|p| p.as_str() == project)
                    || a.role == Some(Role::ChiefOfStaff))
        });
        let project = projects.iter().find(|p| p.name.as_str() == project);
        Ok(agent
            .zip(project)
            .map(|(a, p)| (a.remote_id.clone(), p.remote_id.clone())))
    }

    async fn stored(&self, project: &str) -> Result<Option<StoredSession>, ChatFailure> {
        let all = self
            .store
            .chat_sessions(&self.scope)
            .await
            .map_err(|_| ChatFailure::State)?;
        Ok(all.into_iter().find(|s| s.project == project))
    }

    fn is_gone(&self, project: &str, session: &StoredSession) -> bool {
        self.lock()
            .projects
            .get(project)
            .and_then(|p| p.gone.as_deref())
            == Some(session.session.as_str())
    }

    /// `GET /v1/chat/{project}`: no upstream call.
    pub(crate) async fn get(&self, project: &str) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let session = self.stored(project).await?;
        let live = session.filter(|s| !self.is_gone(project, s));
        let cos = self
            .roster
            .get()
            .iter()
            .find(|(n, _)| n == project)
            .and_then(|(_, c)| c.clone());
        let state = self
            .lock()
            .projects
            .get(project)
            .and_then(|p| p.cos_state)
            .unwrap_or(CosState::Idle);
        Ok(json!({
            "project": project,
            "session": live.map(|s| json!({
                "id": s.session.as_str(),
                "created_at": format_rfc3339(s.created_at),
            })),
            "cos_agent": cos,
            "cos_state": cos_label(state),
        }))
    }

    /// `POST /v1/chat/{project}/session`: one session per project, created once.
    pub(crate) async fn create_session(&self, project: &str) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let _one_at_a_time = self.create.lock().await;
        if let Some(existing) = self.stored(project).await?
            && !self.is_gone(project, &existing)
        {
            return self.get(project).await;
        }
        let Some((agent, remote_project)) = self.remote_ids(project).await? else {
            return Err(ChatFailure::NotAllowed(
                "this project has no Chief of Staff synced to the orchestrator yet".to_owned(),
            ));
        };
        let title = format!("Fogón · {project}");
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
            cos_agent: created.agent,
            created_at: created.created_at,
        };
        self.store
            .put_chat_session(&self.scope, &stored)
            .await
            .map_err(|_| ChatFailure::State)?;
        self.nudge(project);
        self.get(project).await
    }

    /// The answer stored for `key`, `Ok(None)` when it is new, or a conflict when the key was
    /// used with another payload.
    fn repeated(
        &self,
        project: &str,
        key: &str,
        payload: &str,
    ) -> Result<Option<Value>, ChatFailure> {
        let mut shared = self.lock();
        shared
            .sent
            .retain(|(_, stored)| stored.at.elapsed() < IDEMPOTENT_FOR);
        let found = shared
            .sent
            .iter()
            .find(|((p, k), _)| p == project && k == key)
            .map(|(_, stored)| stored);
        match found {
            None => Ok(None),
            Some(stored) if stored.payload == payload => Ok(Some(stored.body.clone())),
            Some(_) => Err(ChatFailure::Conflict(
                "this Idempotency-Key was already used for another message".to_owned(),
            )),
        }
    }

    fn remember_send(&self, project: &str, key: &str, payload: String, body: &Value) {
        let mut shared = self.lock();
        shared.sent.push_back((
            (project.to_owned(), key.to_owned()),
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

    /// `POST /v1/chat/{project}/messages`: one human message to the project's session, or, for an
    /// answer to a note on an issue, one comment under the Chief of Staff's. The `Idempotency-Key`
    /// becomes the `submission_id` (a UUID that is a function of it); a repeated key with the same
    /// message answers what the first send answered.
    pub(crate) async fn send(
        &self,
        project: &str,
        request: SendRequest,
        key: Option<&str>,
    ) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let _one_at_a_time = self.sending.lock().await;
        let payload = request.payload();
        if let Some(key) = key
            && let Some(body) = self.repeated(project, key, &payload)?
        {
            return Ok(body);
        }
        let body = if request.issue_target().is_some() {
            self.reply_to_note(project, &request).await?
        } else {
            self.send_to_session(project, &request, key).await?
        };
        if let Some(key) = key {
            self.remember_send(project, key, payload, &body);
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
        let agent_is_cos = self.agent_is_cos(project, session).await?;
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
            let thread = self.thread(project, &page, agent_is_cos, number == 0);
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

    /// A human message (or the answer to a card of the session) to the project's session.
    async fn send_to_session(
        &self,
        project: &str,
        request: &SendRequest,
        key: Option<&str>,
    ) -> Result<Value, ChatFailure> {
        let session = self
            .stored(project)
            .await?
            .filter(|s| !self.is_gone(project, s))
            .ok_or(ChatFailure::SessionMissing)?;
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
            submission_id(project, key)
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
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .and_then(|d| i64::try_from(d.as_millis()).ok())
            .unwrap_or_default();
        let remote = RemoteMessage {
            id: accepted.as_str().to_owned(),
            role: RemoteRole::User,
            content,
            quick_actions: Vec::new(),
            failure_reason: None,
            created_at: now,
        };
        let own = Context {
            agent_is_cos: false,
            newest_cos: None,
        };
        let built = build(&[remote], &own, &read_header);
        let mut message = built.into_iter().next().ok_or(ChatFailure::State)?;
        // The card was read just now: the answer points at it even before the poller resolves it.
        message.in_reply_to.clone_from(&request.in_reply_to);
        let body = render(&message, &HashMap::new());
        self.sent(&session, &message, &body);
        Ok(body)
    }

    /// The note of the thread that `wanted` (`issue:<comment id>`) names in `project`: its issue,
    /// the issue's key and title, and the message.
    fn find_note(&self, project: &str, wanted: &str) -> Option<(RemoteId, IssueNote, ChatMessage)> {
        let shared = self.lock();
        let scanned = shared.projects.get(project)?.scanned.values();
        scanned.into_iter().find_map(|s| {
            s.notes
                .iter()
                .find(|m| m.id == wanted)
                .map(|m| (s.issue.clone(), s.note.clone(), m.clone()))
        })
    }

    /// An answer to a note on an issue: one human comment under the Chief of Staff's, with
    /// fogond's header. It is not a message to the session: the Chief of Staff does not start
    /// thinking, and no session is needed.
    async fn reply_to_note(
        &self,
        project: &str,
        request: &SendRequest,
    ) -> Result<Value, ChatFailure> {
        let wanted = request.issue_target().unwrap_or_default();
        let (issue, note, message) = self
            .find_note(project, wanted)
            .ok_or(ChatFailure::NotFound("no such note in the chat"))?;
        let card = CardRef::of(&message);
        if request.choice.is_some()
            && !card
                .as_ref()
                .is_some_and(|c| c.accepts(request.choice.as_deref()))
        {
            return Err(ChatFailure::Invalid(
                "the choice is not an option of the card",
            ));
        }
        let parent = wanted
            .strip_prefix("issue:")
            .and_then(|id| RemoteId::new(id).ok())
            .ok_or(ChatFailure::Invalid("the note has no comment to answer"))?;
        let content = message_content(
            &request.text,
            card.as_ref().map(|c| c.id.as_str()),
            request.choice.as_deref(),
        );
        let posted =
            self.port
                .reply(&issue, &parent, &content)
                .await
                .map_err(|error| match error {
                    OrchestratorError::NotFound => {
                        ChatFailure::NotFound("the issue or its comment is gone")
                    }
                    OrchestratorError::Rejected { .. }
                    | OrchestratorError::UnexpectedResponse(_) => {
                        ChatFailure::NotAllowed("the orchestrator refused the comment".to_owned())
                    }
                    _ => ChatFailure::Unavailable,
                })?;
        let reply = human_reply(posted.id.as_str(), posted.at, &note, &request.text, wanted);
        let body = render(&reply, &HashMap::new());
        self.answered(project, wanted, request);
        self.events.append(
            "chat.message",
            &json!({"project": project, "message": body}),
        );
        Ok(body)
    }

    /// Shows the answer on the card of the note until the next read of the issue brings it.
    fn answered(&self, project: &str, note: &str, request: &SendRequest) {
        let mut shared = self.lock();
        let Some(project) = shared.projects.get_mut(project) else {
            return;
        };
        let found = project
            .scanned
            .values_mut()
            .flat_map(|s| s.notes.iter_mut())
            .find(|m| m.id == note);
        if let Some(message) = found
            && message.card.is_some()
            && message.answer.is_none()
        {
            message.answer = Some(Answer {
                choice: request.choice.clone(),
                text: Some(request.text.clone()).filter(|t| !t.is_empty()),
            });
        }
    }

    /// After a send: the human's message and `thinking` go out at once (the poller finds the same
    /// message later and does not repeat it) and the poller turns fast.
    fn sent(&self, session: &StoredSession, message: &ChatMessage, body: &Value) {
        let mut shared = self.lock();
        let name = session.project.clone();
        let project = shared.projects.entry(name.clone()).or_default();
        project.fast_until = Some(Instant::now() + FAST_FOR);
        let known = project.baselined_for.as_deref() == Some(session.session.as_str());
        if !known {
            project.sent_before_baseline =
                Some((session.session.as_str().to_owned(), message.id.clone()));
        }
        let mut events = Vec::new();
        if !known {
            events.push(("chat.message", json!({"project": name, "message": body})));
        }
        if known && project.seen_set.insert(message.id.clone()) {
            project.seen.push_back(message.id.clone());
            while project.seen.len() > SEEN_MAX {
                if let Some(old) = project.seen.pop_front() {
                    project.seen_set.remove(&old);
                }
            }
            events.push(("chat.message", json!({"project": name, "message": body})));
        }
        if project.cos_state != Some(CosState::Thinking) || !known {
            events.push((
                "chat.cos_state",
                json!({"project": name, "cos_state": cos_label(CosState::Thinking)}),
            ));
        }
        project.cos_state = Some(CosState::Thinking);
        for (kind, data) in events {
            self.events.append(kind, &data);
        }
    }

    /// Keeps the poller fast for the next minute.
    pub(crate) fn nudge(&self, project: &str) {
        self.lock()
            .projects
            .entry(project.to_owned())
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
        project: &str,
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
            Some(cursor) if valid && cursor.project == project => {
                Ok((cursor.token.clone(), cursor.lower.clone()))
            }
            _ => Err(ChatFailure::InvalidQuery),
        }
    }

    /// `GET /v1/chat/{project}/messages`.
    pub(crate) async fn messages(
        &self,
        project: &str,
        cursor: Option<&str>,
        limit: u8,
    ) -> Result<Value, ChatFailure> {
        self.guard(project)?;
        let (token, upper) = match cursor {
            Some(id) => self.open_cursor(project, id)?,
            None => (None, None),
        };
        let (notices, notes): (Vec<(ChatMessage, Value)>, Vec<ChatMessage>) = {
            let shared = self.lock();
            shared.projects.get(project).map_or_default(|p| {
                (
                    p.notices.iter().cloned().collect(),
                    p.scanned.values().flat_map(|s| s.notes.clone()).collect(),
                )
            })
        };
        let session = self
            .stored(project)
            .await?
            .filter(|s| !self.is_gone(project, s));
        let mut chat = Vec::new();
        let mut older = None;
        if let Some(session) = &session {
            match self
                .port
                .messages_page(&session.session, token.as_ref(), limit)
                .await
            {
                Ok(page) => {
                    let agent_is_cos = self.agent_is_cos(project, session).await?;
                    chat = self.thread(project, &page, agent_is_cos, cursor.is_none());
                    older = page.older;
                }
                Err(ChatError::SessionGone) => {
                    self.lock()
                        .projects
                        .entry(project.to_owned())
                        .or_default()
                        .gone = Some(session.session.as_str().to_owned());
                }
                Err(_) => return Err(ChatFailure::Unavailable),
            }
        }
        let skeletons: Vec<ChatMessage> = notices
            .iter()
            .map(|(m, _)| m.clone())
            .chain(notes)
            .collect();
        let window = merge(chat, &skeletons, upper.as_ref(), older.is_some());
        let cards: HashMap<&str, &Value> = notices
            .iter()
            .map(|(m, card)| (m.id.as_str(), card))
            .collect();
        let next = window.lower.clone().map(|lower| {
            self.remember_cursor(Cursor {
                project: project.to_owned(),
                token: older,
                lower: Some(lower),
            })
        });
        Ok(json!({
            "messages": window.items.iter().map(|m| render(m, &cards)).collect::<Vec<_>>(),
            "next_cursor": next,
        }))
    }

    /// Whether the session's agent is the project's current Chief of Staff.
    async fn agent_is_cos(
        &self,
        project: &str,
        session: &StoredSession,
    ) -> Result<bool, ChatFailure> {
        let current = self.remote_ids(project).await?.map(|(agent, _)| agent);
        let session_agent = self
            .lock()
            .alive
            .get(session.session.as_str())
            .map_or_else(|| session.cos_agent.clone(), |info| info.agent.clone());
        Ok(current == Some(session_agent))
    }

    /// The messages of a Multica page as the thread shows them. `first` marks the newest page,
    /// where the newest Chief of Staff reply is the one on the page when none is known yet.
    fn thread(
        &self,
        project: &str,
        page: &Page,
        agent_is_cos: bool,
        first: bool,
    ) -> Vec<ChatMessage> {
        let known = self
            .lock()
            .projects
            .get(project)
            .and_then(|p| p.newest_cos.clone());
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
            agent_is_cos,
            newest_cos: newest.as_deref(),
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
            issue: None,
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
        let data = json!({"project": issue.project, "message": render(&message, &cards)});
        let notices = &mut shared
            .projects
            .entry(issue.project.clone())
            .or_default()
            .notices;
        notices.push_back((message, card));
        if notices.len() > NOTICES_MAX {
            notices.pop_front();
        }
        self.events.append("chat.message", &data);
    }

    /// After a collector cycle: reads the comments of the issues whose markers changed and keeps
    /// the Chief of Staff's `to: [human]` notes. The issues present at the first read are the
    /// baseline (their notes are not emitted); a note that appears later is one `chat.message`.
    pub(crate) async fn scan_notes(&self, snapshot: &Snapshot) {
        if self.refused().is_some() {
            return;
        }
        let Ok(cursors) = self.store.issue_cursors(&self.scope).await else {
            return;
        };
        let marks: HashMap<&RemoteId, (i64, i64)> = cursors
            .iter()
            .map(|c| (&c.issue, (c.updated_at.0, c.last_activity_at.0)))
            .collect();
        let mut due = self.changed_issues(snapshot, &marks);
        due.truncate(SCAN_READS);
        let mut chiefs: HashMap<String, Option<RemoteId>> = HashMap::new();
        for (issue, id, mark) in due {
            if !chiefs.contains_key(&issue.project) {
                let agent = self
                    .remote_ids(&issue.project)
                    .await
                    .ok()
                    .flatten()
                    .map(|(agent, _)| agent);
                chiefs.insert(issue.project.clone(), agent);
            }
            let Some(Some(chief)) = chiefs.get(&issue.project) else {
                continue;
            };
            let Ok(comments) = self.port.thread_comments(&id).await else {
                continue;
            };
            let inputs: Vec<NoteInput> = comments
                .iter()
                .map(|c| NoteInput {
                    id: c.id.as_str().to_owned(),
                    at: c.at,
                    by: match c.author.kind {
                        AuthorKind::Agent
                            if c.author.id.as_str().eq_ignore_ascii_case(chief.as_str()) =>
                        {
                            NoteBy::ChiefOfStaff
                        }
                        AuthorKind::Member => NoteBy::Member,
                        _ => NoteBy::Other,
                    },
                    content: c.content.clone(),
                })
                .collect();
            let note = IssueNote {
                key: issue.key.clone(),
                title: issue.title.clone(),
            };
            let mut notes = issue_notes(&note, &inputs, &read_header);
            let excess = notes.len().saturating_sub(NOTES_PER_ISSUE);
            notes.drain(..excess);
            self.keep_notes(
                &issue.project,
                Scanned {
                    mark,
                    issue: id,
                    note,
                    notes,
                },
            );
        }
    }

    /// The issues of the factory's projects whose markers differ from the last read, and the
    /// first time, the baseline set.
    fn changed_issues(
        &self,
        snapshot: &Snapshot,
        marks: &HashMap<&RemoteId, (i64, i64)>,
    ) -> Vec<(IssueRef, RemoteId, (i64, i64))> {
        let mut shared = self.lock();
        let roster = self.roster.get();
        let ours: Vec<_> = snapshot
            .issues()
            .filter(|(issue, _)| roster.iter().any(|(name, _)| *name == issue.project))
            .collect();
        if shared.scan_pending.is_none() {
            shared.scan_pending = Some(ours.iter().map(|(_, id)| id.as_str().to_owned()).collect());
        }
        let mut due = Vec::new();
        for (issue, id) in ours {
            let mark = marks.get(id).copied().unwrap_or_default();
            let known = shared
                .projects
                .get(&issue.project)
                .and_then(|p| p.scanned.get(id.as_str()))
                .map(|s| s.mark);
            if known != Some(mark) {
                due.push((issue.clone(), id.clone(), mark));
            }
        }
        due
    }

    /// Keeps the notes of one read; the ones not seen before go out, unless the issue was read for
    /// the baseline.
    fn keep_notes(&self, project: &str, read: Scanned) {
        let mut shared = self.lock();
        let silent = shared
            .scan_pending
            .as_mut()
            .is_some_and(|pending| pending.remove(read.issue.as_str()));
        let entry = shared.projects.entry(project.to_owned()).or_default();
        let known: HashSet<String> = entry
            .scanned
            .get(read.issue.as_str())
            .map_or_default(|s| s.notes.iter().map(|m| m.id.clone()).collect());
        let fresh: Vec<Value> = read
            .notes
            .iter()
            .filter(|m| !known.contains(&m.id))
            .map(|m| render(m, &HashMap::new()))
            .collect();
        entry.scanned.insert(read.issue.as_str().to_owned(), read);
        if !silent {
            for message in fresh {
                self.events.append(
                    "chat.message",
                    &json!({"project": project, "message": message}),
                );
            }
        }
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
                let p = shared.projects.get(&session.project);
                let fast = p.is_some_and(|p| {
                    p.cos_state == Some(CosState::Thinking)
                        || p.fast_until.is_some_and(|until| Instant::now() < until)
                });
                (fast, p.and_then(|p| p.last_poll))
            };
            if !self.is_gone(&session.project, &session) && (fast || due(last, every)) {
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
            for project in shared.projects.values_mut() {
                project.baselined_for = None;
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
                shared.projects.entry(session.project).or_default().gone =
                    Some(session.session.as_str().to_owned());
            }
        }
    }

    async fn poll(&self, session: &StoredSession) {
        let project = session.project.as_str();
        self.lock()
            .projects
            .entry(project.to_owned())
            .or_default()
            .last_poll = Some(Instant::now());
        let (task, page) = (
            self.port.pending_task(&session.session).await,
            self.port
                .messages_page(&session.session, None, POLL_PAGE)
                .await,
        );
        let (Ok(state), Ok(first)) = (task, page) else {
            if matches!(task, Err(ChatError::SessionGone)) {
                self.mark_gone(session);
            }
            return;
        };
        let mut pages = vec![first];
        let snapshot = self
            .lock()
            .projects
            .get(project)
            .map_or_default(|p| p.seen_set.clone());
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
        let messages: Vec<_> = pages
            .iter()
            .rev()
            .flat_map(|p| p.messages.iter().cloned())
            .collect();
        let combined = Page {
            messages,
            older: None,
        };
        let agent_is_cos = self.agent_is_cos(project, session).await.unwrap_or(false);
        let newest = combined
            .messages
            .iter()
            .rev()
            .find(|m| m.role == RemoteRole::Assistant)
            .map(|m| m.id.clone());
        let context = Context {
            agent_is_cos,
            newest_cos: newest.as_deref(),
        };
        let thread = build(&combined.messages, &context, &read_header);
        self.publish(
            session,
            state,
            &thread,
            newest.map(|id| format!("chat:{id}")),
        );
    }

    fn mark_gone(&self, session: &StoredSession) {
        self.lock()
            .projects
            .entry(session.project.clone())
            .or_default()
            .gone = Some(session.session.as_str().to_owned());
    }

    /// Emits what is new: the baseline emits nothing.
    fn publish(
        &self,
        session: &StoredSession,
        state: CosState,
        thread: &[ChatMessage],
        newest: Option<String>,
    ) {
        let mut shared = self.lock();
        let name = session.project.clone();
        let sid = session.session.as_str().to_owned();
        let mut sent = Vec::new();
        let project = shared.projects.entry(name.clone()).or_default();
        let baseline = project.baselined_for.as_deref() != Some(sid.as_str());
        let chips = newest
            .as_ref()
            .and_then(|id| thread.iter().find(|m| &m.id == id))
            .map_or_default(|m| m.quick_actions.clone());
        // A send that came before this baseline: what follows the human's message is new.
        let after = match project.sent_before_baseline.take() {
            Some((sent_sid, id)) if baseline && sent_sid == sid => {
                thread.iter().position(|m| m.id == id)
            }
            Some(other) if !baseline => {
                project.sent_before_baseline = Some(other);
                None
            }
            _ => None,
        };
        if baseline {
            project.baselined_for = Some(sid);
            project.seen.clear();
            project.seen_set.clear();
        }
        for (index, message) in thread.iter().enumerate() {
            if project.seen_set.contains(&message.id) {
                continue;
            }
            project.seen_set.insert(message.id.clone());
            project.seen.push_back(message.id.clone());
            if !baseline || after.is_some_and(|at| index > at) {
                sent.push((
                    "chat.message",
                    json!({"project": name,
                    "message": render(message, &HashMap::new())}),
                ));
            }
        }
        while project.seen.len() > SEEN_MAX {
            if let Some(old) = project.seen.pop_front() {
                project.seen_set.remove(&old);
            }
        }
        if (!baseline || after.is_some()) && project.cos_state != Some(state) {
            sent.push((
                "chat.cos_state",
                json!({"project": name, "cos_state": cos_label(state)}),
            ));
        }
        let same_message = project.newest_cos == newest;
        if !baseline
            && same_message
            && project.chips != chips
            && let Some(id) = &newest
        {
            sent.push((
                "chat.quick_actions",
                json!({"project": name, "message_id": id,
                "quick_actions": chips_json(&chips)}),
            ));
        }
        project.cos_state = Some(state);
        project.newest_cos = newest;
        project.chips = chips;
        for (kind, data) in sent {
            self.events.append(kind, &data);
        }
    }
}
