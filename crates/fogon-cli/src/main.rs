//! Fogón command line: init, sync, doctor and login.
//!
//! Driving adapter. In the MVP it runs the use cases of `fogon-core` in process (D41).

mod doctor;
mod settings;

use std::io::Write;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Fogón command line: init, sync, doctor and login.
#[derive(Debug, Parser)]
#[command(name = "fogon", version, about)]
struct Cli {
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check that Fogón can work with Multica: it is reachable, accepts the credentials and
    /// reports its version.
    ///
    /// Configuration comes from the environment: `MULTICA_URL` (https, or http only for
    /// localhost), `MULTICA_API_TOKEN` and `MULTICA_WORKSPACE` (the workspace slug).
    /// Exit code 0 when every check passes, 1 otherwise.
    Doctor,
}

fn main() -> ExitCode {
    match Cli::parse().command {
        Some(Command::Doctor) => {
            doctor::run(&mut std::io::stdout(), &mut std::io::stderr(), |name| {
                std::env::var(name).ok()
            })
        }
        None => ExitCode::SUCCESS,
    }
}

/// Writes a line, ignoring a closed pipe: there is nobody left to tell.
fn say(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
}
