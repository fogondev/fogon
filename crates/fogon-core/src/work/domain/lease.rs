use super::error::DomainError;
use super::ids::RunId;
use super::run::{Failure, Run, RunStatus};

/// How long a lease lasts without a heartbeat.
pub const LEASE_TTL_MS: i64 = 60_000;
/// How often a runtime renews its leases.
pub const HEARTBEAT_MS: i64 = 15_000;
/// Attempts a run gets before the queue gives up on it.
pub const MAX_ATTEMPTS: u32 = 3;

/// What an expired lease does to its run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Expiry {
    /// A claimed run that never started goes back to the queue, one attempt later.
    Requeue,
    /// A claimed run out of attempts fails.
    Exhausted,
    /// A running run is lost; `retry` asks for a new run of the next attempt.
    Lost {
        /// Whether the profile asked to retry (`retry_lost`) and attempts remain.
        retry: bool,
    },
}

/// What the lease of `run` calls for at `now`; `None` while it is live or the run holds none.
#[must_use]
pub fn expiry(run: &Run, now: i64) -> Option<Expiry> {
    let lease = run.lease.as_ref()?;
    if !run.status.is_active() || lease.expires_at > now {
        return None;
    }
    Some(match run.status {
        RunStatus::Claimed if run.attempt < MAX_ATTEMPTS => Expiry::Requeue,
        RunStatus::Claimed => Expiry::Exhausted,
        _ => Expiry::Lost {
            retry: run.retry_lost && run.attempt < MAX_ATTEMPTS,
        },
    })
}

impl Run {
    /// A claimed run whose lease lapsed returns to the queue with one more attempt, keeping its
    /// place (`queued_at`).
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless the run is claimed.
    pub fn requeue(&mut self) -> Result<(), DomainError> {
        self.go(RunStatus::Queued)?;
        self.attempt += 1;
        self.runtime = None;
        self.lease = None;
        Ok(())
    }

    /// A claimed run out of attempts fails.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless the run is claimed.
    pub fn exhaust(&mut self, now: i64) -> Result<(), DomainError> {
        self.go(RunStatus::Failed)?;
        self.failure = Some(Failure {
            code: "attempts_exhausted".to_owned(),
            text: format!("no runtime started it in {MAX_ATTEMPTS} attempts"),
        });
        self.finished_at = Some(now);
        self.lease = None;
        Ok(())
    }

    /// A running run whose runtime vanished is lost.
    ///
    /// # Errors
    /// [`DomainError::RunTransition`] unless the run is running.
    pub fn lose(&mut self, now: i64) -> Result<(), DomainError> {
        self.go(RunStatus::Lost)?;
        self.failure = Some(Failure {
            code: "runtime_lost".to_owned(),
            text: "the runtime stopped renewing its lease".to_owned(),
        });
        self.finished_at = Some(now);
        self.lease = None;
        Ok(())
    }

    /// The queued run that retries this (lost) one: the next attempt, queued at `now`, the same
    /// requirements.
    #[must_use]
    pub fn retry(&self, id: RunId, now: i64) -> Self {
        Self {
            id,
            attempt: self.attempt + 1,
            status: RunStatus::Queued,
            runtime: None,
            lease: None,
            cancel_requested: false,
            session_in: None,
            session_out: None,
            messages_to: 0,
            usage: super::run::RunUsage::default(),
            failure: None,
            queued_at: now,
            started_at: None,
            finished_at: None,
            rev: 0,
            ..self.clone()
        }
    }
}
