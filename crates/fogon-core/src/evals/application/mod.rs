//! Use cases of the evals context: `check_suite` and `grade_record`, through the `SuiteSource` port.

mod check;
#[cfg(test)]
mod check_tests;
mod ports;

pub use check::{CheckReport, check_suite, compare_records, grade_record};
pub use ports::{CaseFile, CaseParser, RecordFile, SuiteError, SuiteSource};
