//! `fogon qa run`: the QA runner (D53). Part A1 validates the request and every scenario, and
//! refuses a valid one until the execution of part A2 exists.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::qa::application::{RunRequest, check_request};
use fogon_qa_runner::StdFilesystem;
use fogon_yaml::YamlScenarioParser;

use crate::say;

/// The `fogon qa` subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum QaCommand {
    /// Run QA scenarios against binaries built from an exact commit.
    ///
    /// Everything is checked before anything is built or created: the checkouts must be inside
    /// the working directory and not nested, the scenario files regular files inside a checkout,
    /// and every scenario must match schema version 1 and the confinement rules. Exit code 2 with
    /// one line on stderr when a request or scenario is refused.
    Run {
        /// Scenario files (YAML), inside `--repo` or `--base`.
        #[arg(required = true, value_name = "SCENARIO")]
        scenarios: Vec<PathBuf>,
        /// The checkout to build and run.
        #[arg(long, value_name = "DIR")]
        repo: PathBuf,
        /// The commit `--repo` is at.
        #[arg(long, value_name = "SHA")]
        commit: String,
        /// The evidence directory, inside `<repo>/.fogon/reviews/` or `<repo>/.fogon/tmp/`.
        #[arg(long, value_name = "DIR")]
        out: PathBuf,
        /// A second checkout to compare against.
        #[arg(long, value_name = "DIR", requires = "base_commit")]
        base: Option<PathBuf>,
        /// The commit `--base` is at.
        #[arg(long, value_name = "SHA", requires = "base")]
        base_commit: Option<String>,
    },
}

/// Runs a `qa` subcommand.
pub(crate) fn run(err: &mut dyn Write, command: QaCommand) -> ExitCode {
    let QaCommand::Run {
        scenarios,
        repo,
        commit,
        out,
        base,
        base_commit,
    } = command;
    let request = RunRequest {
        scenarios,
        repo,
        commit,
        out,
        base: base.zip(base_commit),
    };
    match check_request(&request, &StdFilesystem, &YamlScenarioParser) {
        Ok(_) => say(err, "qa: needs part A2 of FOGO-74: nothing can run yet"),
        Err(refusal) => say(err, &format!("qa: {refusal}")),
    }
    ExitCode::from(2)
}
