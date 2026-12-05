//! Fogón command line: init, sync, doctor and login.
//!
//! Driving adapter. In the MVP it runs the use cases of `fogon-core` in process (D41).

mod doctor;

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use fogon_core::factory::application::Environment;

/// Fogón command line: init, sync, doctor and login.
#[derive(Debug, Parser)]
#[command(name = "fogon", version, about)]
struct Cli {
    /// Path to the factory configuration file.
    #[arg(
        long,
        global = true,
        value_name = "PATH",
        default_value = "factory.yaml"
    )]
    config: PathBuf,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Check that Fogón can work with Multica: it is reachable, accepts the credentials and
    /// reports its version.
    ///
    /// The configuration comes from `factory.yaml` (see `--config`; the default is
    /// `./factory.yaml`), in its `orchestrator` section. Before the first request it prints the
    /// host it is going to contact. Exit code 0 when every check passes, 1 otherwise.
    Doctor,
}

/// The process environment, as the `Environment` port.
struct ProcessEnvironment;

impl Environment for ProcessEnvironment {
    fn var(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Some(Command::Doctor) => doctor::run(
            &mut std::io::stdout(),
            &mut std::io::stderr(),
            &cli.config,
            &ProcessEnvironment,
        ),
        None => ExitCode::SUCCESS,
    }
}

/// Writes a line, ignoring a closed pipe: there is nobody left to tell.
fn say(out: &mut dyn Write, line: &str) {
    let _ = writeln!(out, "{line}");
}
