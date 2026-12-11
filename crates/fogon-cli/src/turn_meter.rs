//! `fogon turn-meter`: the `PostToolUse` hook of E-002. It reads the hook event on stdin, reads the
//! session transcript the event points to and prints the JSON that adds one line of context. A
//! meter must never break a turn: whatever cannot be read prints nothing and exits 0.

use std::io::{Read, Write};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use fogon_claude_code::{MAX_TRANSCRIPT_BYTES, hook_output, transcript_path};
use fogon_core::factory::domain::Limits;

/// A hook event is a few kilobytes; nothing near this.
const MAX_EVENT_BYTES: u64 = 4 * 1024 * 1024;

/// Runs the hook; `now` is the clock, in seconds since the Unix epoch, `limits` those of the run.
pub(crate) fn run(
    out: &mut dyn Write,
    stdin: &mut dyn Read,
    now: u64,
    limits: Option<Limits>,
) -> ExitCode {
    if let Some(output) = measure(stdin, now, limits) {
        let _ = writeln!(out, "{output}");
    }
    ExitCode::SUCCESS
}

fn measure(stdin: &mut dyn Read, now: u64, limits: Option<Limits>) -> Option<String> {
    let mut event = String::new();
    stdin
        .take(MAX_EVENT_BYTES)
        .read_to_string(&mut event)
        .ok()?;
    let file = std::fs::File::open(transcript_path(&event)?).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_TRANSCRIPT_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if u64::try_from(bytes.len()).ok()? > MAX_TRANSCRIPT_BYTES {
        return None;
    }
    hook_output(&String::from_utf8_lossy(&bytes), now, limits)
}

/// The clock of the real hook.
pub(crate) fn clock() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}
