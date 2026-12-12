//! The use cases of triggers (S13, D159): configuring them and firing one. Adapters (the signed
//! webhook of the orchestrator's HTTP face, the poll of a local one) turn what they see into a
//! [`TriggerEvent`] and call [`TriggerService::fire`]; the rules (which events, which repositories,
//! one ticket per delivery, the agent's own maximum of parallel runs) live here once.

use std::sync::Arc;

use async_trait::async_trait;

use super::control_plane::{ControlPlane, CreateTicket, Posted};
use super::error::WorkError;
use super::ports::Clock;
use crate::work::domain::{
    AgentName, DomainError, Origin, TicketId, Trigger, TriggerEvent, TriggerName, WorkspaceName,
    is_delivery_id,
};

/// Where triggers live: their configuration, the secret that signs their webhook and the deliveries
/// they already answered. SQL, if any, never leaves the adapter.
#[async_trait]
pub trait TriggerStore: Send + Sync {
    /// Creates or replaces a trigger's configuration. The secret is not touched.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn put_trigger(&self, trigger: &Trigger) -> Result<(), WorkError>;

    /// A trigger by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn trigger(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<Trigger>, WorkError>;

    /// The triggers of a workspace, by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn triggers(&self, workspace: &WorkspaceName) -> Result<Vec<Trigger>, WorkError>;

    /// Deletes a trigger with its secret and its delivery record; `false` when there was none.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn delete_trigger(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<bool, WorkError>;

    /// Deletes every trigger of an agent (it was deleted); returns how many went.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn delete_triggers_of_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<u64, WorkError>;

    /// Sets the secret that signs the trigger's webhook, replacing the one it had. It is the only
    /// place the secret is kept and no list, export or read of a trigger returns it.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown trigger.
    async fn put_webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        secret: &str,
    ) -> Result<(), WorkError>;

    /// The secret of the trigger's webhook, for the signature check.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<String>, WorkError>;

    /// The ticket a delivery of a trigger already made, if any.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    async fn delivered(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        delivery: &str,
    ) -> Result<Option<TicketId>, WorkError>;
}

/// What firing a trigger did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fired {
    /// A ticket was made and a run queued for the agent.
    Created(Box<Posted>),
    /// The delivery had already made this ticket: nothing changed.
    Replayed(TicketId),
    /// The trigger does not react to this event.
    Ignored,
}

/// A trigger saved by [`TriggerService::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// The trigger as stored.
    pub trigger: Trigger,
    /// The webhook secret, only when the trigger was created: it is shown once and kept nowhere a
    /// person can read it again.
    pub secret: Option<String>,
}

/// The trigger use cases over their ports.
#[derive(Clone)]
pub struct TriggerService {
    store: Arc<dyn TriggerStore>,
    plane: ControlPlane,
    clock: Arc<dyn Clock>,
}

impl TriggerService {
    /// The use cases over their ports.
    #[must_use]
    pub fn new(store: Arc<dyn TriggerStore>, plane: ControlPlane, clock: Arc<dyn Clock>) -> Self {
        Self {
            store,
            plane,
            clock,
        }
    }

    /// The time to stamp a new trigger with.
    #[must_use]
    pub fn now_ms(&self) -> i64 {
        self.clock.now_ms()
    }

    /// Saves a trigger: a new one gets `fresh_secret` (returned once), an existing one keeps its
    /// secret and takes the new configuration (its creation time stays).
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the project or the agent is not in the workspace;
    /// [`WorkError::Conflict`] when the agent is not assigned to the project.
    pub async fn apply(
        &self,
        mut trigger: Trigger,
        fresh_secret: &str,
    ) -> Result<Applied, WorkError> {
        self.plane
            .project_in(&trigger.workspace, &trigger.project)
            .await?;
        if self
            .plane
            .agent(&trigger.workspace, &trigger.agent)
            .await?
            .is_none()
        {
            return Err(WorkError::NotFound {
                kind: "agent",
                id: crate::shared::domain::quote(trigger.agent.as_str()),
            });
        }
        if !self
            .plane
            .agents_of_project(&trigger.workspace, &trigger.project)
            .await?
            .contains(&trigger.agent)
        {
            return Err(WorkError::Conflict(format!(
                "the agent {} is not assigned to the project {}",
                trigger.agent, trigger.project
            )));
        }
        let known = self
            .store
            .trigger(&trigger.workspace, &trigger.name)
            .await?;
        if let Some(known) = &known {
            trigger.created_at = known.created_at;
        }
        self.store.put_trigger(&trigger).await?;
        let secret = if known.is_none() {
            self.store
                .put_webhook_secret(&trigger.workspace, &trigger.name, fresh_secret)
                .await?;
            Some(fresh_secret.to_owned())
        } else {
            None
        };
        Ok(Applied { trigger, secret })
    }

    /// Replaces the secret of a trigger's webhook.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown trigger.
    pub async fn rotate(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        secret: &str,
    ) -> Result<(), WorkError> {
        self.store.put_webhook_secret(workspace, name, secret).await
    }

    /// The triggers of a workspace.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn list(&self, workspace: &WorkspaceName) -> Result<Vec<Trigger>, WorkError> {
        self.store.triggers(workspace).await
    }

    /// A trigger by name.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn get(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<Trigger>, WorkError> {
        self.store.trigger(workspace, name).await
    }

    /// Deletes a trigger.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when there is none.
    pub async fn delete(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<(), WorkError> {
        if self.store.delete_trigger(workspace, name).await? {
            Ok(())
        } else {
            Err(WorkError::NotFound {
                kind: "trigger",
                id: crate::shared::domain::quote(name.as_str()),
            })
        }
    }

    /// Forgets the triggers of an agent that was deleted.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn forget_agent(
        &self,
        workspace: &WorkspaceName,
        agent: &AgentName,
    ) -> Result<u64, WorkError> {
        self.store.delete_triggers_of_agent(workspace, agent).await
    }

    /// The secret a webhook of the trigger is signed with; none for an unknown trigger.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like.
    pub async fn webhook_secret(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
    ) -> Result<Option<String>, WorkError> {
        self.store.webhook_secret(workspace, name).await
    }

    /// An event reached a trigger: when it reacts to the event, a ticket is made for its agent
    /// and a run queued, once per delivery id.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] for an unknown trigger; [`WorkError::Domain`] for a delivery id that
    /// is not 1 to 128 printable ASCII bytes; the errors of creating the ticket.
    pub async fn fire(
        &self,
        workspace: &WorkspaceName,
        name: &TriggerName,
        event: &TriggerEvent,
    ) -> Result<Fired, WorkError> {
        let trigger =
            self.store
                .trigger(workspace, name)
                .await?
                .ok_or_else(|| WorkError::NotFound {
                    kind: "trigger",
                    id: crate::shared::domain::quote(name.as_str()),
                })?;
        if !trigger.matches(event) {
            return Ok(Fired::Ignored);
        }
        if !is_delivery_id(&event.delivery) {
            return Err(DomainError::Invalid(
                "the delivery id is 1 to 128 printable ASCII characters".to_owned(),
            )
            .into());
        }
        if let Some(ticket) = self
            .store
            .delivered(workspace, name, &event.delivery)
            .await?
        {
            return Ok(Fired::Replayed(ticket));
        }
        let create = CreateTicket {
            project: trigger.project.clone(),
            title: event.render(&trigger.title),
            description: event.render(&trigger.body),
            origin: Origin::Trigger,
            send_to_work: true,
        };
        match self
            .plane
            .create_triggered_ticket(create, &trigger.agent, name, &event.delivery)
            .await
        {
            Ok(posted) => Ok(Fired::Created(Box::new(posted))),
            // Two deliveries of one id at once: the store let one in.
            Err(WorkError::Conflict(reason)) => {
                match self
                    .store
                    .delivered(workspace, name, &event.delivery)
                    .await?
                {
                    Some(ticket) => Ok(Fired::Replayed(ticket)),
                    None => Err(WorkError::Conflict(reason)),
                }
            }
            Err(other) => Err(other),
        }
    }
}

// ---- the poll of a local orchestrator (D159)

/// What reading the events of a repository found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoEvents {
    /// Nothing changed since the etag (a conditional request answered `304`).
    NotModified,
    /// The events, newest first as the source sends them, each with its numeric id, and the etag to
    /// ask with next time.
    Fresh {
        /// The etag of this answer.
        etag: Option<String>,
        /// The events that map to a [`TriggerEvent`]; the others are not here.
        events: Vec<(u64, TriggerEvent)>,
    },
}

/// Where a local orchestrator reads the events of a repository: GitHub through the user's own `gh`
/// (the second adapter of the `Trigger` port, next to the signed webhook).
#[async_trait]
pub trait RepoEventSource: Send + Sync {
    /// The events of `repo` (`owner/name`), as a conditional request when `etag` is given.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] when the source cannot be read.
    async fn events(&self, repo: &str, etag: Option<&str>) -> Result<RepoEvents, WorkError>;
}

/// What one pass of the poller did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PollReport {
    /// Repositories read.
    pub polled: usize,
    /// Of them, the ones whose etag still held.
    pub unchanged: usize,
    /// Tickets made.
    pub created: usize,
    /// Repositories that could not be read, or events that could not be fired.
    pub failed: usize,
}

#[derive(Debug, Default)]
struct RepoState {
    etag: Option<String>,
    /// The id of the newest event handled; none until the repository was read once.
    last: Option<u64>,
}

/// Turns the events a source reports into trigger firings, for the triggers of every workspace that
/// list the repository. The first read of a repository only marks where it is: what happened before
/// the orchestrator looked is history, never a ticket. Each pass asks again with the etag, so a
/// quiet repository costs a `304`. The delivery id of an event is `gh-event-<id>`, so an event
/// seen twice (a restart) makes one ticket.
pub struct TriggerPoller {
    service: TriggerService,
    plane: ControlPlane,
    source: Arc<dyn RepoEventSource>,
    seen: std::sync::Mutex<std::collections::HashMap<String, RepoState>>,
}

impl TriggerPoller {
    /// A poller over `source`.
    #[must_use]
    pub fn new(
        service: TriggerService,
        plane: ControlPlane,
        source: Arc<dyn RepoEventSource>,
    ) -> Self {
        Self {
            service,
            plane,
            source,
            seen: std::sync::Mutex::default(),
        }
    }

    fn state<R>(
        &self,
        change: impl FnOnce(&mut std::collections::HashMap<String, RepoState>) -> R,
    ) -> R {
        change(
            &mut self
                .seen
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }

    /// One pass over every repository some trigger lists.
    ///
    /// # Errors
    /// [`WorkError::Unavailable`] and the like when the triggers cannot be read; a repository that
    /// cannot be read is counted in the report and the pass goes on.
    pub async fn poll_once(&self) -> Result<PollReport, WorkError> {
        let mut triggers = Vec::new();
        for workspace in self.plane.workspaces().await? {
            triggers.extend(self.service.list(&workspace.name).await?);
        }
        let mut repos: Vec<String> = triggers
            .iter()
            .flat_map(|trigger| trigger.repos.iter().cloned())
            .collect();
        repos.sort();
        repos.dedup();
        let mut report = PollReport::default();
        for repo in repos {
            report.polled += 1;
            let etag = self.state(|all| all.get(&repo).and_then(|s| s.etag.clone()));
            match self.source.events(&repo, etag.as_deref()).await {
                Ok(RepoEvents::NotModified) => report.unchanged += 1,
                Ok(RepoEvents::Fresh { etag, events }) => {
                    self.handle(&repo, etag, events, &triggers, &mut report)
                        .await;
                }
                Err(_) => report.failed += 1,
            }
        }
        Ok(report)
    }

    #[allow(clippy::too_many_arguments)] // one pass's state, kept apart from the poller's
    async fn handle(
        &self,
        repo: &str,
        etag: Option<String>,
        mut events: Vec<(u64, TriggerEvent)>,
        triggers: &[Trigger],
        report: &mut PollReport,
    ) {
        events.sort_by_key(|(id, _)| *id);
        let newest = events.last().map(|(id, _)| *id);
        let last = self.state(|all| all.get(repo).and_then(|s| s.last));
        let Some(last) = last else {
            // The first look: mark the place, make nothing.
            self.state(|all| {
                let slot = all.entry(repo.to_owned()).or_default();
                slot.etag = etag;
                slot.last = Some(newest.unwrap_or(0));
            });
            return;
        };
        let mut done = last;
        let mut complete = true;
        'events: for (id, event) in events.iter().filter(|(id, _)| *id > last) {
            for trigger in triggers
                .iter()
                .filter(|t| t.repos.iter().any(|r| r == repo))
            {
                match self
                    .service
                    .fire(&trigger.workspace, &trigger.name, event)
                    .await
                {
                    Ok(Fired::Created(_)) => report.created += 1,
                    Ok(Fired::Replayed(_) | Fired::Ignored) => {}
                    Err(_) => {
                        report.failed += 1;
                        complete = false;
                        break 'events;
                    }
                }
            }
            done = *id;
        }
        self.state(|all| {
            let slot = all.entry(repo.to_owned()).or_default();
            slot.last = Some(done);
            // A failure keeps the old etag: the next pass reads the events again.
            slot.etag = if complete { etag } else { None };
        });
    }
}
