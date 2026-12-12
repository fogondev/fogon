use super::agent::AgentName;
use super::conversation::Conversation;
use super::error::DomainError;
use super::ids::{ConversationId, RunId, TicketId};
use super::project::AgentProfile;

/// Extra time past the watchdog's limit before the orchestrator asks the runtime to stop.
pub const WATCHDOG_GRACE_MS: i64 = 60_000;

/// The states of a run (D126).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RunStatus {
    /// Waiting for a runtime.
    Queued,
    /// A runtime holds the lease and has not started yet.
    Claimed,
    /// The agent runs.
    Running,
    /// Finished well.
    Succeeded,
    /// Finished badly.
    Failed,
    /// Stopped on request.
    Cancelled,
    /// The runtime vanished while it ran.
    Lost,
}

impl RunStatus {
    /// Every state.
    pub const ALL: [Self; 7] = [
        Self::Queued,
        Self::Claimed,
        Self::Running,
        Self::Succeeded,
        Self::Failed,
        Self::Cancelled,
        Self::Lost,
    ];

    /// The name stored.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Claimed => "claimed",
            Self::Running => "running",
            Self::Succeeded => "succeeded",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::Lost => "lost",
        }
    }

    /// Reads a stored name.
    ///
    /// # Errors
    /// [`DomainError::Unknown`] for any other name.
    pub fn parse(name: &str) -> Result<Self, DomainError> {
        Self::ALL
            .into_iter()
            .find(|status| status.as_str() == name)
            .ok_or_else(|| DomainError::Unknown {
                kind: "run status",
                name: crate::shared::domain::quote(name),
            })
    }

    /// The transition table of the design. A claimed run whose attempts ran out also goes to
    /// `Failed` (a clarification of the design: "up to 3 attempts, then failed").
    #[must_use]
    pub fn can_become(self, to: Self) -> bool {
        use RunStatus::{Cancelled, Claimed, Failed, Lost, Queued, Running, Succeeded};
        matches!(
            (self, to),
            (Queued, Claimed | Cancelled)
                | (Claimed, Running | Queued | Failed | Cancelled)
                | (Running, Succeeded | Failed | Cancelled | Lost)
        )
    }

    /// Whether the run is over.
    #[must_use]
    pub fn is_final(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Failed | Self::Cancelled | Self::Lost
        )
    }

    /// Whether a runtime holds it (`Claimed` or `Running`).
    #[must_use]
    pub fn is_active(self) -> bool {
        matches!(self, Self::Claimed | Self::Running)
    }
}

/// The right of a runtime to a run, until `expires_at` unless renewed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lease {
    /// The runtime that holds it.
    pub runtime: String,
    /// When it lapses, Unix milliseconds.
    pub expires_at: i64,
    /// The last renewal.
    pub last_heartbeat: i64,
}

/// Tokens a turn used, as the turn meter counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunUsage {
    /// Input tokens.
    pub input_tokens: u64,
    /// Output tokens.
    pub output_tokens: u64,
    /// Tokens read from the cache.
    pub cache_read_tokens: u64,
    /// Tokens written to the cache.
    pub cache_creation_tokens: u64,
}

/// Why a run did not succeed: a stable code and a short text with no provider data.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// The code (`runtime_lost`, `attempts_exhausted`, a runtime's own).
    pub code: String,
    /// A short text.
    pub text: String,
}

/// What a run asks of the runtime that claims it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requirements {
    /// The provider that must run it.
    pub provider: String,
    /// The only runtime that may run it.
    pub runtime: Option<String>,
    /// A label the runtime must have.
    pub label: Option<String>,
}

/// What a runtime gets when it claims a run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimGrant {
    /// The claiming runtime.
    pub runtime: String,
    /// The thread's last message the turn will see.
    pub messages_to: u32,
    /// The provider session to resume, when the ticket's lives on this runtime.
    pub session_in: Option<String>,
}

/// How a runtime reports a run's end.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// `Succeeded`, `Failed` or `Cancelled`.
    pub status: RunStatus,
    /// The tokens it used.
    pub usage: RunUsage,
    /// The provider session it produced.
    pub session: Option<String>,
    /// Why it failed.
    pub failure: Option<Failure>,
}

/// What cancelling did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CancelEffect {
    /// The run is cancelled now (nobody was running it).
    Cancelled,
    /// The runtime must stop it; it hears at its next heartbeat or events reply.
    Requested,
}

/// A turn of the agent on a ticket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    /// Its id.
    pub id: RunId,
    /// The ticket.
    pub ticket: TicketId,
    /// The project's name.
    pub project: String,
    /// The attempt, from 1.
    pub attempt: u32,
    /// Where it stands.
    pub status: RunStatus,
    /// What it asks of a runtime.
    pub requirements: Requirements,
    /// Whether a lost run is queued again.
    pub retry_lost: bool,
    /// The minutes the watchdog counts from.
    pub max_minutes: u32,
    /// The runtime that claimed it.
    pub runtime: Option<String>,
    /// The lease, while a runtime holds it.
    pub lease: Option<Lease>,
    /// Whether a person asked to stop it.
    pub cancel_requested: bool,
    /// The session it resumed.
    pub session_in: Option<String>,
    /// The session it produced.
    pub session_out: Option<String>,
    /// The thread's last message it sees (set at the claim).
    pub messages_to: u32,
    /// The tokens it used.
    pub usage: RunUsage,
    /// Why it did not succeed.
    pub failure: Option<Failure>,
    /// When it was queued (a retry keeps the first time), Unix milliseconds.
    pub queued_at: i64,
    /// When it started.
    pub started_at: Option<i64>,
    /// When it ended.
    pub finished_at: Option<i64>,
    /// The revision the store checks before it writes.
    pub rev: u64,
    /// The conversation this run is a turn of (S9, D145); none for a run of a ticket. A turn is
    /// never a ticket's: its `ticket` holds the conversation's id and no ticket has that id.
    pub conversation: Option<ConversationId>,
    /// The agent the run was queued for (L51, D154): its ticket's agent (or the project's default)
    /// when the run was queued, and the conversation's agent for a turn. Caps, history and
    /// execution read it instead of the ticket, so a reassigned ticket never moves a run that is
    /// already in play. None for a run queued before it existed whose ticket named no agent, and
    /// for a project that has none; such a run counts for no agent.
    pub agent: Option<AgentName>,
}

impl Run {
    /// A queued turn of a conversation: the agent answers it read-only (the `talk` profile). Its
    /// `ticket` carries the conversation's id, so every place that names a run names a thing; the
    /// store keeps turns apart from the runs of tickets.
    #[must_use]
    pub fn enqueue_turn(
        id: RunId,
        conversation: &Conversation,
        project: &str,
        profile: &AgentProfile,
        now: i64,
    ) -> Self {
        let mut run = Self::enqueue(
            id,
            TicketId::new(conversation.id.as_str()),
            project,
            profile,
            now,
        )
        .for_agent(Some(conversation.agent.clone()));
        run.retry_lost = false;
        run.conversation = Some(conversation.id.clone());
        run
    }

    /// The run, queued for `agent` (the snapshot of L51).
    #[must_use]
    pub fn for_agent(mut self, agent: Option<AgentName>) -> Self {
        self.agent = agent;
        self
    }

    /// Whether this is the turn of a conversation.
    #[must_use]
    pub fn is_turn(&self) -> bool {
        self.conversation.is_some()
    }

    /// A queued run of the ticket, with what the profile asks of a runtime.
    #[must_use]
    pub fn enqueue(
        id: RunId,
        ticket: TicketId,
        project: &str,
        profile: &AgentProfile,
        now: i64,
    ) -> Self {
        Self {
            id,
            ticket,
            project: project.to_owned(),
            attempt: 1,
            status: RunStatus::Queued,
            requirements: profile.requirements(),
            retry_lost: profile.retry_lost,
            max_minutes: profile.max_minutes(),
            runtime: None,
            lease: None,
            cancel_requested: false,
            session_in: None,
            session_out: None,
            messages_to: 0,
            usage: RunUsage::default(),
            failure: None,
            queued_at: now,
            started_at: None,
            finished_at: None,
            rev: 0,
            conversation: None,
            agent: None,
        }
    }

    pub(super) fn go(&mut self, to: RunStatus) -> Result<(), DomainError> {
        if !self.status.can_become(to) {
            return Err(DomainError::RunTransition {
                from: self.status,
                to,
            });
        }
        self.status = to;
        Ok(())
    }

    /// A runtime takes the run: it holds the lease for `ttl_ms`.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless the run is queued.
    pub fn claim(&mut self, grant: ClaimGrant, now: i64, ttl_ms: i64) -> Result<(), DomainError> {
        self.go(RunStatus::Claimed)?;
        self.lease = Some(Lease {
            runtime: grant.runtime.clone(),
            expires_at: now + ttl_ms,
            last_heartbeat: now,
        });
        self.runtime = Some(grant.runtime);
        self.messages_to = grant.messages_to;
        self.session_in = grant.session_in;
        Ok(())
    }

    /// The agent starts.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless the run is claimed.
    pub fn start(&mut self, now: i64) -> Result<(), DomainError> {
        self.go(RunStatus::Running)?;
        self.started_at = Some(now);
        Ok(())
    }

    /// A heartbeat: the lease lapses `ttl_ms` after `now`.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless a runtime holds the run.
    pub fn renew(&mut self, now: i64, ttl_ms: i64) -> Result<(), DomainError> {
        match (&mut self.lease, self.status.is_active()) {
            (Some(lease), true) => {
                lease.last_heartbeat = now;
                lease.expires_at = now + ttl_ms;
                Ok(())
            }
            _ => Err(DomainError::RunTransition {
                from: self.status,
                to: self.status,
            }),
        }
    }

    /// The runtime reports the end of a running run.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless the run is running and the outcome is `Succeeded`,
    /// `Failed` or `Cancelled` (`Lost` is the orchestrator's verdict, never a runtime's).
    pub fn finish(&mut self, outcome: Outcome, now: i64) -> Result<(), DomainError> {
        if !matches!(
            outcome.status,
            RunStatus::Succeeded | RunStatus::Failed | RunStatus::Cancelled
        ) {
            return Err(DomainError::RunTransition {
                from: self.status,
                to: outcome.status,
            });
        }
        self.go(outcome.status)?;
        self.usage = outcome.usage;
        self.session_out = outcome.session;
        self.failure = outcome.failure;
        self.end(now);
        Ok(())
    }

    fn end(&mut self, now: i64) {
        self.finished_at = Some(now);
        self.lease = None;
    }

    /// A person asks to stop the run: queued and claimed runs end now, a running one is asked to.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] when the run is over.
    pub fn cancel(&mut self, now: i64) -> Result<CancelEffect, DomainError> {
        if self.status == RunStatus::Running {
            self.cancel_requested = true;
            return Ok(CancelEffect::Requested);
        }
        self.go(RunStatus::Cancelled)?;
        self.end(now);
        Ok(CancelEffect::Cancelled)
    }

    /// Whether `runtime` holds the run right now: it owns an unexpired lease on an active run.
    #[must_use]
    pub fn holds(&self, runtime: &str, now: i64) -> bool {
        self.status.is_active()
            && self
                .lease
                .as_ref()
                .is_some_and(|lease| lease.runtime == runtime && lease.expires_at > now)
    }

    /// When the orchestrator asks a running run to stop on its own: 150 % of its minutes plus a
    /// grace of a minute, counted from the start.
    #[must_use]
    pub fn watchdog_deadline(&self) -> Option<i64> {
        if self.status != RunStatus::Running {
            return None;
        }
        let limit_ms = i64::from(self.max_minutes) * 60_000 * 3 / 2;
        self.started_at.map(|at| at + limit_ms + WATCHDOG_GRACE_MS)
    }

    /// Whether the watchdog must ask for the stop now (and nobody has).
    #[must_use]
    pub fn past_watchdog(&self, now: i64) -> bool {
        !self.cancel_requested
            && self
                .watchdog_deadline()
                .is_some_and(|deadline| now > deadline)
    }
}
