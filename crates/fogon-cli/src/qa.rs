//! `fogon qa run`: the QA runner (D53). It checks the request and every scenario, builds each
//! checkout and runs the scenarios with captured evidence.

use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Subcommand;
use fogon_core::qa::application::{RunDeps, RunRequest, run_request};
use fogon_qa_runner::{
    CargoBuilder, StdEvidenceStore, StdFilesystem, StdProcessRunner, StdWorkspace,
};
use fogon_yaml::YamlScenarioParser;

use crate::say;

/// The `fogon qa` subcommands.
#[derive(Debug, Subcommand)]
pub(crate) enum QaCommand {
    /// Run QA scenarios against binaries built from an exact commit.
    ///
    /// Everything is checked before anything is built or created: the checkouts must be clean, at
    /// the given commit, inside the working directory and not nested, and every scenario must
    /// match schema version 1 and the confinement rules. Exit codes: 0 every step passed, 1 a
    /// step failed or timed out, 2 refused input, 3 the build failed.
    Run {
        /// Scenario files (YAML), inside `--repo` or `--base`.
        #[arg(required = true, value_name = "SCENARIO")]
        scenarios: Vec<PathBuf>,
        /// The checkout to build and run.
        #[arg(long, value_name = "DIR")]
        repo: PathBuf,
        /// The commit `--repo` is at (the full 40 digits).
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
pub(crate) fn run(out: &mut dyn Write, err: &mut dyn Write, command: QaCommand) -> ExitCode {
    let QaCommand::Run {
        scenarios,
        repo,
        commit,
        out: out_dir,
        base,
        base_commit,
    } = command;
    let request = RunRequest {
        scenarios,
        repo,
        commit,
        out: out_dir,
        base: base.zip(base_commit),
    };
    let home = std::env::var("HOME").unwrap_or_default();
    let deps = RunDeps {
        fs: &StdFilesystem,
        parser: &YamlScenarioParser,
        workspace: &StdWorkspace::default(),
        builder: &CargoBuilder::default(),
        runner: &StdProcessRunner,
        store: &StdEvidenceStore,
    };
    let outcome = run_request(&request, &home, &deps);
    for line in &outcome.stdout {
        say(out, line);
    }
    if let Some(line) = &outcome.stderr {
        say(err, line);
    }
    ExitCode::from(outcome.code)
}
