//! D71: Brasa learns from finished issues. A lesson is kept only if it cites a verified outcome
//! (ADR-001), and an issue's outcomes (verdicts, CI, QA, the merge) arrive after each role's own
//! turn; a role asked to reflect at the end of its turn has nothing to cite, and in practice it
//! does not reflect at all. So:
//!
//! - on its turns on an open issue, each agent gets one wakeup, registered by the turn hook
//!   outside the sandbox, for when the issue reaches `done`;
//! - the woken run is told to reflect, and the end-of-turn hook keeps it going until the agent
//!   closed its part of the task (`reflect`, with or without lessons).

use brasa_core::Brasa;
use brasa_core::application::ports::{Clock, EventQuery, EvidenceProvider, MemoryStore};
use brasa_core::domain::{EventKind, TaskId};
use brasa_mcp::Host as _;

use crate::FogonHost;

/// The status at which an issue's agents reflect.
pub const REFLECT_AT: &str = "done";

/// Statuses after which an issue gets no more work, and no new wakeup.
const FINISHED: [&str; 2] = ["done", "cancelled"];

/// What the turn hook did about the run's reflection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scheduled {
    /// A wakeup now waits for the issue to be done.
    Registered,
    /// One was already there (live or spent): nothing added.
    AlreadyWaiting,
    /// The issue is finished: a wakeup now would fire at once, again and again.
    Finished,
}

/// Where the run's reflection stands, at the end of a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reflection {
    /// The issue is not done: no reflection is due.
    NotDue,
    /// The agent closed its part of the task.
    Closed,
    /// The issue is done and the agent has not reflected yet.
    Missing,
}

/// What the woken run is told to do.
#[must_use]
pub fn reflection_instruction(key: &str, profile: &str) -> String {
    format!(
        "{key} is done, so Fogón woke you to reflect on it (D71). Call `outcomes` with the task \
         {key}, then call `reflect` once with the task {key}: up to five short lessons that would \
         help every future {profile}, each citing the outcome ids that back it. If no outcome \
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
    let (run, issue, ports) = host.runs.current().await?;
    if FINISHED.contains(&issue.status.as_str()) {
        return Ok(Scheduled::Finished);
    }
    let waiting = ports
        .waits_for_status(&issue.id, &run.agent_id, REFLECT_AT)
        .await
        .map_err(|e| format!("the issue's wakeups cannot be read: {e}"))?;
    if waiting {
        return Ok(Scheduled::AlreadyWaiting);
    }
    let instruction = reflection_instruction(&issue.key, host.identity().profile.as_str());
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
    let (issue, _) = host.runs.issue().await?;
    if issue.status != REFLECT_AT {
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
