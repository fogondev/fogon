//! Use cases of the QA context: checking a `fogon qa run` request before anything runs.

mod check;
#[cfg(test)]
mod check_tests;
mod ports;

pub use check::{RunRequest, check_request};
pub use ports::{PathKind, QaFilesystem, ScenarioParser};
