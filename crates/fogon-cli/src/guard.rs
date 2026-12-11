//! `fogon guard`: the `PreToolUse` hook of the agents.

use std::io::Write;
use std::path::Path;
use std::process::ExitCode;

use fogon_claude_code::run_guard;

/// Reads the tool call from stdin, decides, and reports: exit 0 to allow, 2 to block with one
/// line on stderr. Nothing is ever written to stdout.
pub(crate) fn run(
    err: &mut dyn Write,
    stdin: &mut dyn std::io::Read,
    policy: Option<&Path>,
    home: Option<&str>,
) -> ExitCode {
    let verdict = run_guard(policy, stdin, home);
    if let Some(line) = verdict.message() {
        let _ = writeln!(err, "{line}");
    }
    ExitCode::from(verdict.exit_code())
}
