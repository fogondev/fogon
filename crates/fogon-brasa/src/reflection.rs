//! D71: Brasa learns from finished issues. A lesson is kept only if it cites a verified outcome
//! (ADR-001), and an issue's outcomes (verdicts, CI, QA, the merge) arrive after each role's own
//! turn; a role asked to reflect at the end of its turn has nothing to cite, and in practice it
//! does not reflect at all. So:
//!
//! - on its turns on an open issue, each agent gets one wakeup, registered by the turn hook
//!   outside the sandbox, for when the issue reaches `ready_for_human`: every gate has spoken by
//!   then, and the issue is still open. Not `done`: Multica disables every wakeup of an issue the
//!   moment it reaches `done` or `cancelled`, before checking them (verified live on FOGO-127
//!   and FOGO-128, 2026-12-07), so a wakeup waiting for `done` never fires;
//! - the woken run is told to reflect, and the end-of-turn hook keeps it going until the agent
//!   closed its part of the task (`reflect`, with or without lessons).

use brasa_core::Brasa;
use brasa_core::application::ports::{Clock, EventQuery, EvidenceProvider, MemoryStore};
use brasa_core::domain::{EventKind, TaskId};
use brasa_mcp::Host as _;

use crate::FogonHost;

/// The status at which an issue's agents reflect: the last one before the human closes it.
pub const REFLECT_AT: &str = "ready_for_human";

/// Statuses at or after [`REFLECT_AT`]: no new wakeup (one would fire at once, or never).
const PAST_REFLECTION: [&str; 3] = [REFLECT_AT, "done", "cancelled"];

/// Statuses in which a run owes its reflection until it closed its part.
const OWED: [&str; 2] = [REFLECT_AT, "done"];

/// What the turn hook did about the run's reflection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheduled {
    /// A wakeup now waits for the issue to reach [`REFLECT_AT`].
    Registered,
    /// One was already there (live or spent): nothing added.
    AlreadyWaiting,
    /// The issue is at [`REFLECT_AT`] or later: a wakeup now would fire at once, or never.
    Finished,
    /// The run works on no issue (a chat turn): there is nothing to reflect on.
    NoIssue,
}

/// Where the run's reflection stands, at the end of a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reflection {
    /// The issue has not reached [`REFLECT_AT`]: no reflection is due.
    NotDue,
    /// The agent closed its part of the task.
    Closed,
    /// The issue reached [`REFLECT_AT`] (or `done`) and the agent has not reflected yet.
    Missing,
}

/// What the woken run is told to do.
#[must_use]
pub fn reflection_instruction(key: &str, project: &str) -> String {
    format!(
        "{key} is ready for the human, so its gates have all spoken and Fogón woke you to reflect \
         on it (D71). Call `outcomes` with the task \
         {key}, then call `reflect` once with the task {key}: up to five short lessons that would \
         help every future session on {project}, each citing the outcome ids that back it. If no outcome \
         taught anything, call `reflect` with no lessons; if `reflect` answers that your part \
         is already closed, you are done. Do nothing else: do not change the issue, its assignee \
         or the repository."
    )
}

/// Registers the run's agent to be woken once, to reflect, when the issue reaches
/// [`REFLECT_AT`]; nothing when one already waits or the issue is finished.
///
/// # Errors
/// A reason, naming no secret, when the run or the orchestrator cannot be read or written.
pub async fn schedule_reflection(host: &FogonHost) -> Result<Scheduled, String> {
    let Some((run, issue, ports)) = host.runs.current_if_any().await? else {
        return Ok(Scheduled::NoIssue);
    };
    if PAST_REFLECTION.contains(&issue.status.as_str()) {
        return Ok(Scheduled::Finished);
    }
    let waiting = ports
        .waits_for_status(&issue.id, &run.agent_id, REFLECT_AT)
        .await
        .map_err(|e| format!("the issue's wakeups cannot be read: {e}"))?;
    if waiting {
        return Ok(Scheduled::AlreadyWaiting);
    }
    let instruction = reflection_instruction(&issue.key, host.identity().space.as_str());
    ports
        .wake_at_status(&issue.id, &run.agent_id, REFLECT_AT, &instruction)
        .await
        .map_err(|e| format!("the reflection wakeup cannot be registered: {e}"))?;
    Ok(Scheduled::Registered)
}

/// Whether the run's agent still owes the reflection of its issue.
///
/// # Errors
/// A reason when the run, its issue or the memory cannot be read.
pub async fn reflection_state<S: MemoryStore, E: EvidenceProvider, C: Clock>(
    memory: &Brasa<S, E, C>,
    host: &FogonHost,
) -> Result<Reflection, String> {
    // A chat turn works on no issue: nothing is owed.
    let Some((_, issue, _)) = host.runs.current_if_any().await? else {
        return Ok(Reflection::NotDue);
    };
    if !OWED.contains(&issue.status.as_str()) {
        return Ok(Reflection::NotDue);
    }
    let identity = host.identity();
    let task = TaskId::new(issue.key).map_err(|e| e.to_string())?;
    let closes = memory
        .store()
        .events(&EventQuery {
            space: identity.space.clone(),
            entry: None,
            task: Some(task),
            kinds: vec![EventKind::Closed],
            limit: 1_000,
        })
        .await
        .map_err(|e| e.to_string())?;
    let agent = identity.agent.to_string();
    if closes.iter().any(|event| event.event.actor == agent) {
        Ok(Reflection::Closed)
    } else {
        Ok(Reflection::Missing)
    }
}
