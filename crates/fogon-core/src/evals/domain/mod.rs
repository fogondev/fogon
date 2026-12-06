//! Values of the evals context: cases, run records, effect grading, globs.

mod case;
mod compare;
#[cfg(test)]
mod compare_tests;
mod glob;
mod grade;
#[cfg(test)]
mod grade_tests;
mod header;
mod record;
mod redact;
mod rubric;
mod script;
#[cfg(test)]
mod rubric_tests;
mod text;

pub use compare::{
    CaseComparison, Comparison, CriterionRate, Graded, Side, compare, percent_delta,
};
pub use redact::{REDACTED, redact};
pub use script::{
    MAX_SLEEP_MS, SCRIPT_TOOLS, ScriptStep, ScriptedAgent, WriteStep, relative_inside,
};
pub use rubric::{AppliesTo, Check, Criterion, Language, Rubric, RubricFailure, evaluate};
pub use text::{is_hidden, printable};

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
