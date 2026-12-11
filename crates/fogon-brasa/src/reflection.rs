//! D71: Brasa learns from finished issues. A lesson is kept only if it cites a verified outcome
//! (ADR-001).
//!
//! When the issue reaches `ready_for_human` (or `done`), the end-of-turn hook keeps the agent going
//! until it closed its part of the task (`reflect`, with or without lessons).

use brasa_core::Brasa;
use brasa_core::application::ports::{Clock, EventQuery, EvidenceProvider, MemoryStore};
use brasa_core::domain::{EventKind, TaskId};
use brasa_mcp::Host as _;

use crate::FogonHost;

/// The status at which an issue's agents reflect: the last one before the human closes it.
pub const REFLECT_AT: &str = "ready_for_human";

/// Statuses in which a run owes its reflection until it closed its part.
const OWED: [&str; 2] = [REFLECT_AT, "done"];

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
        "{key} is ready for the human, so Fogón asks you to reflect on it (D71). Call `outcomes` with the task \
         {key}, then call `reflect` once with the task {key}: up to five short lessons that would \
         help every future session on {project}, each citing the outcome ids that back it. If no outcome \
         taught anything, call `reflect` with no lessons; if `reflect` answers that your part \
         is already closed, you are done. Do nothing else: do not change the issue, its assignee \
         or the repository."
    )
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
