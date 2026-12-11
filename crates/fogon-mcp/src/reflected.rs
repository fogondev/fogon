//! `fogon-mcp reflected`: the hook Claude Code runs when an agent's turn is about to end (D71).
//! In a run on an issue at `ready_for_human` (or `done`) whose agent has not closed its part of the task yet, it blocks the
//! end once, telling the agent to reflect. Anywhere else it does nothing.
//!
//! It never traps a run: when Claude Code reports that a stop hook already kept the turn going
//! (`stop_hook_active`), or anything cannot be read, it lets the turn end, with one stderr line
//! for a problem.

use std::io::{Read, Write};
use std::process::ExitCode;

use fogon_brasa::Reflection;
use serde_json::{Value, json};

use crate::ServeArgs;
use crate::serve::{Failure, compose, validate};

/// A hook event is a few kilobytes; anything near this is not one.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// Reads the `Stop` event on `stdin` and, when the reflection is still owed, prints the decision
/// that keeps the turn going.
pub(crate) fn run(args: &ServeArgs, stdin: &mut dyn Read) -> ExitCode {
    let mut event = Vec::new();
    let _ = stdin.take(MAX_EVENT_BYTES).read_to_end(&mut event);
    let already = serde_json::from_slice::<Value>(&event)
        .ok()
        .and_then(|event| event.get("stop_hook_active")?.as_bool())
        .unwrap_or(false);
    if already {
        return ExitCode::SUCCESS;
    }
    match owed(args) {
        Ok(Some(key)) => {
            let decision = json!({
                "decision": "block",
                "reason": format!(
                    "Before you finish: {key} is ready for the human and you have not reflected on it yet \
                     (D71). {}",
                    fogon_brasa::reflection_instruction(&key, &args.project)
                ),
            });
            let _ = writeln!(std::io::stdout(), "{decision}");
        }
        Ok(None) => {}
        Err(failure) => {
            let _ = writeln!(
                std::io::stderr(),
                "fogon-mcp reflected: {}; the turn ends",
                failure.message()
            );
        }
    }
    ExitCode::SUCCESS
}

/// The issue key when the run's agent still owes its reflection.
fn owed(args: &ServeArgs) -> Result<Option<String>, Failure> {
    let settings = validate(args)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| Failure::Runtime(format!("runtime: {e}")))?;
    runtime.block_on(async {
        let (memory, host) = compose(settings).await?;
        let state = fogon_brasa::reflection_state(&memory, &host)
            .await
            .map_err(Failure::Runtime)?;
        if state != Reflection::Missing {
            return Ok(None);
        }
        let task = host.current_task().await.map_err(Failure::Runtime)?;
        Ok(task.map(|task| task.to_string()))
    })
}
