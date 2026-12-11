//! `fogon-mcp pack`: the hook Claude Code runs before every turn of an agent (D64, Brasa step 3).
//! It prints the run's context pack, which Claude Code adds to the agent's context. It runs
//! outside the agent's sandbox, so it can read Brasa's database, which the sandbox hides; it
//! reads the run's issue with the run's own credential, like the server (D66).
//!
//! It never fails the turn: every problem is one line on stderr, nothing on stdout, and exit 0.

use std::io::{Read, Write};
use std::process::ExitCode;

use crate::ServeArgs;
use crate::serve::{Failure, compose, validate};

/// A hook event is a few kilobytes; the prompt can be longer, but nothing near this.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// Reads (and ignores) the hook event on `stdin`, then prints the pack on stdout.
pub(crate) fn run(args: &ServeArgs, stdin: &mut dyn Read) -> ExitCode {
    // Claude Code writes the event whatever the hook does with it; read it so it never blocks.
    let _ = std::io::copy(&mut stdin.take(MAX_EVENT_BYTES), &mut std::io::sink());
    match pack(args) {
        Ok(text) => {
            let _ = std::io::stdout().write_all(text.as_bytes());
        }
        Err(failure) => {
            let _ = writeln!(
                std::io::stderr(),
                "fogon-mcp pack: {}; no context pack this turn",
                failure.message()
            );
        }
    }
    ExitCode::SUCCESS
}

/// The pack of the current run.
fn pack(args: &ServeArgs) -> Result<String, Failure> {
    let settings = validate(args)?;
    let budget = settings.budget;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()
        .map_err(|e| Failure::Runtime(format!("runtime: {e}")))?;
    runtime.block_on(async {
        let (memory, host) = compose(settings).await?;
        fogon_brasa::turn_pack(&memory, &host, budget)
            .await
            .map_err(Failure::Runtime)
    })
}
