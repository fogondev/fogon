//! Use cases of the evals context: `check_suite`, `grade_record`, `compare_records` and `run_case`,
//! through the `SuiteSource`, `CaseWorkspace`, `AgentRunner` and `RecordSink` ports.

mod check;
#[cfg(test)]
mod check_tests;
mod ports;
mod run;

pub use check::{CheckReport, check_suite, compare_records, grade_record};
pub use ports::{CaseFile, CaseParser, RecordFile, SuiteError, SuiteSource};
pub use run::{
    AgentRunner, CaseWorkspace, Prepared, RecordSink, RunOptions, RunOutcome, run_case,
};
