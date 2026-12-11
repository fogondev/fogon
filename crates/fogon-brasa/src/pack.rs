//! The context pack Fogón pushes into every turn of an agent (D64, Brasa step 3).
//!
//! A pack the agent has to remember to ask for is a pack it skips: the first live run after the
//! rollout called no memory tool at all. So the turn hook builds it for the run's own issue and
//! the project's memory, within the budget, and Claude Code adds it to the agent's context.

use brasa_core::Brasa;
use brasa_core::application::ports::{Clock, EvidenceProvider, MemoryStore};
use brasa_core::domain::{ContextRequest, render_pack};
use brasa_mcp::Host as _;

use crate::FogonHost;

/// The context pack of the current run, as Markdown framed as data: the project's long-term rules,
/// the task's notes and linked lessons, within `budget_tokens`; what does not fit is a pointer.
/// A run on no issue (a chat turn) gets the project's memory only.
///
/// # Errors
/// A reason, naming no secret, when there is no run or its issue or the memory cannot be read.
pub async fn turn_pack<S: MemoryStore, E: EvidenceProvider, C: Clock>(
    memory: &Brasa<S, E, C>,
    host: &FogonHost,
    budget_tokens: usize,
) -> Result<String, String> {
    let task = host.current_task().await?;
    let identity = host.identity();
    let request = ContextRequest {
        space: identity.space.clone(),
        profile: identity.profile.clone(),
        task: task.clone(),
        query: String::new(),
        budget_tokens,
        since: None,
    };
    let pack = memory
        .context_pack(&request)
        .await
        .map_err(|e| e.to_string())?;
    let Some(task) = task else {
        return Ok(format!(
            "Fogón put the memory of {} here before this turn (D64). This turn is not on an \
             issue (a chat turn), so it holds the rules and lessons of your project. Call \
             `context_pack` with a query to rank earlier lessons for what you are about to do, \
             and `recall` for the pointers.\n\n{}",
            identity.space,
            render_pack(&pack)
        ));
    };
    Ok(format!(
        "Fogón put the memory of {} for {task} here before this turn (D64). Call \
         `context_pack` with a query to rank earlier lessons for what you are about to do, and \
         `recall` for the pointers. Do not call `reflect` now: when the issue is ready for the human, Fogón \
         wakes you to reflect on its verified outcomes (D71).\n\n{}",
        identity.space,
        render_pack(&pack)
    ))
}
