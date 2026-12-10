//! Values of the evals context: cases, run records, effect grading, globs.

mod calls;
mod case;
mod compare;
#[cfg(test)]
mod compare_tests;
mod container;
#[cfg(test)]
mod container_tests;
mod experiment;
#[cfg(test)]
mod experiment_tests;
mod glob;
mod grade;
#[cfg(test)]
mod grade_tests;
mod header;
mod judge;
mod preflight;
#[cfg(test)]
mod preflight_tests;
mod record;
mod redact;
mod rubric;
#[cfg(test)]
mod rubric_tests;
mod script;
mod stats;
#[cfg(test)]
mod stats_tests;
mod stream;
mod text;

pub use calls::{MAX_TOOL_CALLS, tool_label};
pub use compare::{
    CaseComparison, Comparison, CriterionRate, Graded, JudgeRate, MIN_CASES, MIN_RUNS,
    MetricSummary, PassSummary, SIGNIFICANCE, Samples, Side, SideRate, compare, percent_delta,
};
pub use experiment::{Card, Rule, RuleLine, RuleVerdict, Winner, case_summary, winner};
pub use redact::{REDACTED, redact};
pub use rubric::{
    APPROVED_GRADER_MODELS, AppliesTo, Check, Criterion, CriterionKind, Grader, Language, Rubric,
    RubricFailure, criterion_applies, evaluate,
};
pub use script::{
    MAX_SLEEP_MS, SCRIPT_TOOLS, ScriptStep, ScriptedAgent, WriteStep, relative_inside,
};
pub use stats::{
    CasePasses, Direction, Interval, RESAMPLES, SEED, bootstrap_median_change,
    bootstrap_pass_difference, fisher_exact, wilson,
};
pub use stream::{
    DEFAULT_CASE_BUDGET, EVAL_MAX_TIMEOUT_SECONDS, EVAL_TOKEN_CAP, MAX_LINE_BYTES,
    MAX_MESSAGE_ID_BYTES, MAX_MESSAGE_IDS, MAX_RUN_ROOT_BYTES, StreamEvent, ToolCall, TurnMeter,
};
pub use text::{is_hidden, printable};

pub use case::{
    BranchSpec, Budget, Case, CheckConclusion, CheckSpec, CommentSpec, CommentsExpect, Expectation,
    FilesExpect, IssueSpec, Limits, ParentSpec, PrExpect, PrSpec,
};
pub use container::{
    CPUS, ContainerSpec, EVAL_IMAGE, EVAL_MOUNT, HostContext, MEMORY, MIN_EVAL_CLI_VERSION,
    PIDS_LIMIT, SpecError, TMPFS, TOKEN_ENV, TOKEN_PREFIX, TokenProblem, cli_version_is_enough,
    image_tag, is_cli_version, is_content_id, is_local_endpoint, parse_token, refuse_agent_context,
};
pub use glob::Glob;
pub use grade::{CaseGrade, CostGrade, Failure, GradeError, Tokens, grade};
pub use header::MessageHeader;
pub use judge::{
    Asked, CALL_BASE_TOKENS, CALL_CRITERION_TOKENS, GRADER_PROMPT_VERSION, Judgment,
    JudgmentGrader, MAX_MESSAGE_CHARS, MAX_REASON_CHARS, Verdict, call_estimate, clean_reason,
    render_prompt, visible,
};
pub use preflight::{
    Finding, MountFact, PreflightHost, ProcessFacts, STAND_IN_PATH, STAND_IN_VARIABLE,
    parse_mountinfo, parse_process_status, preflight,
};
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
