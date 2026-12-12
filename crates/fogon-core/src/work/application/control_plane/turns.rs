//! The turns of a conversation (S9, D145, T5.2). A turn is a [`Run`] that belongs to a
//! conversation instead of a ticket: the runtime claims it, starts it and closes it like any
//! run, and the control plane keeps it apart from the runs of tickets (their store, counts and
//! tickets are untouched). Posting a human message queues one turn unless one is already
//! active; the agent's reply is appended to the thread when the turn ends; a message that
//! arrived meanwhile queues the next turn.

use super::{
    Completion, ControlPlane, EventsAck, HeartbeatReply, SweepReport, TASK_MESSAGES, capped,
    effective_guardrails,
};
use crate::work::application::RunTask;
use crate::work::application::error::WorkError;
use crate::work::application::prompts::talk_system;
use crate::work::domain::{
    Author, ClaimRequest, Conversation, ConversationId, ConversationMessage, Expiry, LEASE_TTL_MS,
    MAX_ATTEMPTS, NewConversationMessage, Run, RunEvent, RunStatus, WorkspaceName, expiry,
};

/// The most of a failure's text a turn shows the person.
const MAX_FAILURE_LINE: usize = 400;

impl ControlPlane {
    /// Queues a turn for `conversation` unless one is queued, claimed or running.
    ///
    /// # Errors
    /// [`WorkError::NotFound`] when the conversation's project or agent is gone.
    pub(super) async fn queue_turn_for(
        &self,
        conversation: &Conversation,
    ) -> Result<Option<Run>, WorkError> {
        let Some(name) = conversation.project.as_deref() else {
            return Ok(None);
        };
        // A conversation that spent its budget starts no more work (a message that arrived while
        // the last turn ran waits in the thread; the person is told when the turn ends).
        if self.with_budget(conversation.clone()).await?.budget_spent() {
            return Ok(None);
        }
        let project = self.project(name).await?;
        let profile = self.profile_of(&project, Some(&conversation.agent)).await?;
        let turn = Run::enqueue_turn(
            crate::work::domain::RunId::new(self.ids.next_id()),
            conversation,
            &project.name,
            &profile,
            self.clock.now_ms(),
        );
        if self.store.queue_turn(&turn).await? {
            self.waker.wake();
            Ok(Some(turn))
        } else {
            Ok(None)
        }
    }

    /// The conversation a turn belongs to.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn conversation_of_turn(&self, run: &Run) -> Result<Conversation, WorkError> {
        let id = run
            .conversation
            .as_ref()
            .ok_or_else(|| WorkError::NotFound {
                kind: "conversation",
                id: run.id.to_string(),
            })?;
        self.store
            .conversation(id)
            .await?
            .ok_or_else(|| WorkError::NotFound {
                kind: "conversation",
                id: id.to_string(),
            })
    }

    /// The ticket-shaped view of the conversation of a turn, for the tools that read through a
    /// ticket (memory). It is never stored.
    ///
    /// # Errors
    /// [`WorkError::NotFound`].
    pub async fn turn_ticket(&self, run: &Run) -> Result<crate::work::domain::Ticket, WorkError> {
        Ok(self.conversation_of_turn(run).await?.as_ticket())
    }

    /// One claim of a turn, if any queued turn suits the runtime.
    pub(super) async fn claim_turn(
        &self,
        workspace: &WorkspaceName,
        request: &ClaimRequest,
    ) -> Result<Option<RunTask>, WorkError> {
        let Some(mut run) = self
            .store
            .claim_next_turn(workspace, request, self.clock.now_ms(), LEASE_TTL_MS)
            .await?
        else {
            return Ok(None);
        };
        let conversation = self.conversation_of_turn(&run).await?;
        let mut project = self.project(&run.project).await?;
        let agent = self.agent_for(&project, Some(&conversation.agent)).await?;
        let mut guardrails = effective_guardrails(&project, agent.as_ref());
        // A conversation changes nothing: the scripts that prepare or prove a change have no
        // work here (`commands` and `network` still bind the guard and the egress policy).
        guardrails.before_start.clear();
        guardrails.before_done.clear();
        if let Some(agent) = &agent {
            project.profile = agent.profile.clone();
            // The turns run with the agent's talk model and effort; each unset one keeps the
            // profile's, which is what its work runs use.
            if let Some(model) = &agent.talk_settings.model {
                project.profile.model = Some(model.clone());
            }
            if let Some(effort) = &agent.talk_settings.effort {
                project.profile.effort = Some(effort.clone());
            }
        }
        project.profile = capped(project.profile, &guardrails);
        run.max_minutes = guardrails.limits.cap_minutes(run.max_minutes);
        let lease = run
            .lease
            .clone()
            .ok_or_else(|| WorkError::Corrupt("a claimed turn has no lease".to_owned()))?;
        // The person's messages since the last turn that ended well (the agent's own replies are
        // already in its session).
        let seen = self
            .store
            .turns_of(&conversation.id)
            .await?
            .iter()
            .filter(|t| t.id != run.id && t.status == RunStatus::Succeeded)
            .map(|t| t.messages_to)
            .max()
            .unwrap_or(0);
        let messages: Vec<_> = self
            .store
            .conversation_messages(&conversation.id, seen, TASK_MESSAGES)
            .await?
            .into_iter()
            .filter(|m| m.author == Author::Human && m.seq <= run.messages_to)
            .map(|m| m.as_message())
            .collect();
        let ticket = conversation.as_ticket();
        let mut prompt = self
            .prompts
            .pack_for(&ticket, &project, agent.as_ref(), &messages)
            .await?;
        prompt.system = talk_system(prompt.system);
        prompt.max_tokens = guardrails.limits.cap_tokens(prompt.max_tokens);
        let budget = self.with_budget(conversation).await?;
        prompt.budget_tokens = Some(budget.budget_tokens.saturating_sub(budget.spent_tokens));
        let sandbox_image = agent.as_ref().and_then(|agent| agent.sandbox_image.clone());
        // A conversation is read-only (S9): none of the agent's MCP servers is started for it.
        let mcp_servers = Vec::new();
        Ok(Some(RunTask {
            session: run.session_in.clone(),
            run,
            ticket,
            project,
            agent: agent.map(|agent| agent.name),
            messages,
            lease,
            prompt,
            guardrails,
            sandbox_image,
            mcp_servers,
        }))
    }

    pub(super) async fn heartbeat_turns(
        &self,
        runtime: &str,
        now: i64,
        reply: &mut HeartbeatReply,
    ) -> Result<(), WorkError> {
        for mut turn in self
            .store
            .turns_in(&[RunStatus::Claimed, RunStatus::Running])
            .await?
        {
            if turn
                .lease
                .as_ref()
                .is_none_or(|lease| lease.runtime != runtime)
            {
                continue;
            }
            if !turn.holds(runtime, now) {
                reply.lost.push(turn.id);
                continue;
            }
            turn.renew(now, LEASE_TTL_MS)?;
            if turn.cancel_requested {
                reply.cancel.push(turn.id.clone());
            }
            reply.renewed.push(turn.id.clone());
            self.store.commit_turn(&turn).await?;
        }
        Ok(())
    }

    pub(super) async fn start_turn(&self, mut held: Run) -> Result<Run, WorkError> {
        held.start(self.clock.now_ms())?;
        self.store.commit_turn(&held).await?;
        held.rev += 1;
        Ok(held)
    }

    /// The events of a turn are acknowledged and not kept: a conversation has no run history
    /// (the thread is the record). They renew the lease and carry a pending cancel.
    pub(super) async fn turn_events(
        &self,
        mut held: Run,
        batch: &[RunEvent],
    ) -> Result<EventsAck, WorkError> {
        held.renew(self.clock.now_ms(), LEASE_TTL_MS)?;
        let cancel = held.cancel_requested;
        self.store.commit_turn(&held).await?;
        Ok(EventsAck {
            acked_seq: batch.last().map_or(0, |event| event.seq),
            cancel,
        })
    }

    /// Closes a turn: the session it produced goes to the conversation, the agent's reply (or why
    /// it failed) goes to the thread, and a message that arrived meanwhile queues the next turn.
    pub(super) async fn complete_turn(
        &self,
        mut held: Run,
        completion: Completion,
    ) -> Result<Run, WorkError> {
        let now = self.clock.now_ms();
        let session = completion.outcome.session.clone();
        held.finish(completion.outcome, now)?;
        self.store.commit_turn(&held).await?;
        held.rev += 1;
        let conversation = self.conversation_of_turn(&held).await?;
        if let Some(session) = session {
            // The session is the conversation's to resume; a closed one no longer takes it.
            self.record_session_of_turn(&conversation.id, &session)
                .await?;
        }
        let line = match held.status {
            RunStatus::Succeeded => Some(
                completion
                    .result
                    .map(|result| result.summary)
                    .filter(|text| !text.trim().is_empty())
                    .unwrap_or_else(|| "(the agent ended the turn without a reply)".to_owned()),
            ),
            RunStatus::Failed if stopped_for_budget(&held) => {
                Some(budget_line(&self.with_budget(conversation.clone()).await?))
            }
            RunStatus::Failed => Some(failure_line(&held)),
            _ => None,
        };
        if let Some(text) = line {
            self.say(&conversation.id, &text).await?;
        }
        self.queue_next_turn(&held, &conversation).await?;
        self.waker.wake();
        Ok(held)
    }

    async fn record_session_of_turn(
        &self,
        id: &ConversationId,
        session: &str,
    ) -> Result<(), WorkError> {
        match self
            .store
            .set_conversation_session(id, session, self.clock.now_ms())
            .await
        {
            Ok(_) | Err(WorkError::Conflict(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// The agent says something in the thread; a closed conversation takes nothing.
    async fn say(&self, id: &ConversationId, text: &str) -> Result<(), WorkError> {
        let message =
            NewConversationMessage::new(id.clone(), Author::Agent, text, self.clock.now_ms())?;
        match self.store.append_conversation_message(message).await {
            Ok(_) | Err(WorkError::Conflict(_)) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Queues the next turn when the person wrote after the one that just ended saw the thread.
    async fn queue_next_turn(
        &self,
        ended: &Run,
        conversation: &Conversation,
    ) -> Result<(), WorkError> {
        let fresh = self.store.conversation(&conversation.id).await?;
        if fresh.is_none_or(|c| c.status != crate::work::domain::ConversationStatus::Open) {
            return Ok(());
        }
        let waiting = self
            .store
            .conversation_messages(&conversation.id, ended.messages_to, 1_000)
            .await?
            .iter()
            .any(|m: &ConversationMessage| m.author == Author::Human);
        if waiting && self.queue_turn_for(conversation).await?.is_none() {
            let spent = self.with_budget(conversation.clone()).await?;
            // A turn stopped for the budget already said so.
            if spent.budget_spent() && !stopped_for_budget(ended) {
                self.say(&conversation.id, &budget_line(&spent)).await?;
            }
        }
        Ok(())
    }

    /// Ends the turns of a conversation that closed: queued ones now, a running one is asked to stop.
    pub(super) async fn cancel_turns_of(&self, id: &ConversationId) -> Result<(), WorkError> {
        let now = self.clock.now_ms();
        for mut turn in self.store.turns_of(id).await? {
            if turn.status.is_final() {
                continue;
            }
            turn.cancel(now)?;
            self.store.commit_turn(&turn).await?;
        }
        Ok(())
    }

    /// The sweep of the leases for turns: a lapsed claim returns to the queue (or fails after
    /// three attempts), a running turn whose runtime vanished is lost (a turn is never retried:
    /// the person writes again) and the watchdog asks an overdue one to stop. With `released`,
    /// the turns of that runtime are settled as if their leases had lapsed now.
    pub(super) async fn sweep_turns(
        &self,
        released: Option<&str>,
        report: &mut SweepReport,
    ) -> Result<(), WorkError> {
        let now = self.clock.now_ms();
        for mut turn in self
            .store
            .turns_in(&[RunStatus::Claimed, RunStatus::Running])
            .await?
        {
            let verdict = match released {
                Some(runtime) => {
                    if turn.lease.as_ref().is_none_or(|l| l.runtime != runtime) {
                        continue;
                    }
                    Some(match turn.status {
                        RunStatus::Claimed if turn.attempt < MAX_ATTEMPTS => Expiry::Requeue,
                        RunStatus::Claimed => Expiry::Exhausted,
                        _ => Expiry::Lost { retry: false },
                    })
                }
                None => match expiry(&turn, now) {
                    Some(verdict) => Some(verdict),
                    None if turn.past_watchdog(now) => {
                        turn.cancel(now)?;
                        report.cancel_requested.push(turn.id.clone());
                        None
                    }
                    None => continue,
                },
            };
            match verdict {
                Some(Expiry::Requeue) => {
                    turn.requeue()?;
                    report.requeued.push(turn.id.clone());
                }
                Some(Expiry::Exhausted) => {
                    turn.exhaust(now)?;
                    report.failed.push(turn.id.clone());
                }
                Some(Expiry::Lost { .. }) => {
                    turn.lose(now)?;
                    report.lost.push(turn.id.clone());
                }
                None => {}
            }
            self.store.commit_turn(&turn).await?;
            if turn.status.is_final() {
                let conversation = self.conversation_of_turn(&turn).await?;
                self.say(&conversation.id, &failure_line(&turn)).await?;
                self.queue_next_turn(&turn, &conversation).await?;
            }
        }
        if !report.requeued.is_empty() {
            self.waker.wake();
        }
        Ok(())
    }
}

/// The failure code of a turn the runtime stopped for passing the conversation's token budget.
pub(crate) const BUDGET_EXHAUSTED: &str = "budget_exhausted";

/// Whether the runtime stopped the turn for passing the budget.
fn stopped_for_budget(turn: &Run) -> bool {
    turn.failure
        .as_ref()
        .is_some_and(|failure| failure.code == BUDGET_EXHAUSTED)
}

/// What a person reads when the budget of a conversation is spent: no more turns, and what to do.
fn budget_line(conversation: &Conversation) -> String {
    format!(
        "This conversation spent its token budget ({} of {} tokens), so it takes no more messages. \
         Open a new conversation, or raise the agent's talk budget.",
        conversation.spent_tokens, conversation.budget_tokens
    )
}

/// What a person reads when a turn did not end well.
fn failure_line(turn: &Run) -> String {
    let (code, text) = turn
        .failure
        .as_ref()
        .map_or(("failed", String::new()), |f| {
            (f.code.as_str(), f.text.clone())
        });
    let text: String = text.chars().take(MAX_FAILURE_LINE).collect();
    if text.is_empty() {
        format!("This turn did not finish ({code}). Write again to retry.")
    } else {
        format!("This turn did not finish ({code}): {text} Write again to retry.")
    }
}
