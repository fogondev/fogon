//! Values of the evals context: cases, run records, effect grading, globs.

mod case;
mod glob;
mod grade;
#[cfg(test)]
mod grade_tests;
mod header;
mod record;

use serde::Deserialize;

pub use case::{
    BranchSpec, Budget, Case, CommentSpec, CommentsExpect, Expectation, FilesExpect, IssueSpec,
    Limits, PrExpect,
};
pub use glob::Glob;
pub use grade::{CaseGrade, CostGrade, Failure, GradeError, Tokens, grade};
pub use header::MessageHeader;
pub use record::{
    BranchEffect, CommentEffect, Effects, Inputs, PrEffect, RunRecord, StatusMove, Turn, UsageEntry,
};

/// The versioned rubric for the prose the brigade writes. Version 1 has no criteria yet.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rubric {
    /// Bumped whenever a criterion changes meaning.
    pub version: u32,
    /// One line per version.
    #[serde(default)]
    pub changelog: Vec<String>,
}

/// What the suite is checked against: the role pack and the workflow, reduced to names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BrigadeView {
    /// Role ids of the pack.
    pub roles: std::collections::BTreeSet<String>,
    /// Status keys of the workflow.
    pub statuses: std::collections::BTreeSet<String>,
    /// For each role, the statuses it handles.
    pub handled: std::collections::BTreeMap<String, std::collections::BTreeSet<String>>,
}
