//! `brasa`: the command line of [`brasa_cli`].

use std::io::Write as _;
use std::process::ExitCode;

use clap::Parser;

/// Look at and manage the memory of a team of AI agents.
#[derive(Debug, Parser)]
#[command(name = "brasa", version, about)]
struct Cli {
    #[command(flatten)]
    args: brasa_cli::Args,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let mut out = std::io::stdout();
    match brasa_cli::run(&cli.args, &mut out) {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            let _ = writeln!(std::io::stderr(), "brasa: {message}");
            ExitCode::FAILURE
        }
    }
}
