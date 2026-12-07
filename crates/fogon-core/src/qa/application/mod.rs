//! Use cases of the QA context: checking a `fogon qa run` request and running it.

mod check;
#[cfg(test)]
mod check_tests;
mod exec_ports;
mod ports;
mod provision;
mod run;
#[cfg(test)]
mod run_tests;

pub use check::{RunRequest, check_request};
pub use exec_ports::{
    BuildFailure, Builder, BuiltBinaries, CloneState, Emulator, EvidenceStore, InputLine,
    ProcessRunner, Sandbox, Source, SourceClone, StepSpec, Workspace,
};
pub use ports::{PathKind, QaFilesystem, ScenarioParser};
pub use run::{RunDeps, RunOutcome, check_programs, run_request};
