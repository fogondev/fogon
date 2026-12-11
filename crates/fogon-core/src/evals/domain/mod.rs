//! Values of the evals context: cases, run records, effect grading, globs.

mod calls;
mod case;
mod container;
#[cfg(test)]
mod container_tests;
mod glob;
mod grade;
#[cfg(test)]
mod grade_tests;
mod judge;
mod preflight;
#[cfg(test)]
mod preflight_tests;
mod record;
mod redact;
mod rubric;
#[cfg(test)]
mod rubric_tests;
mod stream;
mod text;

pub use calls::{MAX_TOOL_CALLS, tool_label};
pub use redact::{REDACTED, redact};
pub use rubric::{
    APPROVED_GRADER_MODELS, Check, Criterion, CriterionKind, Grader, Language, Rubric,
    RubricFailure, evaluate,
};
pub use stream::{
    DEFAULT_CASE_BUDGET, EVAL_MAX_TIMEOUT_SECONDS, EVAL_TOKEN_CAP, MAX_LINE_BYTES,
    MAX_MESSAGE_ID_BYTES, MAX_MESSAGE_IDS, MAX_RUN_ROOT_BYTES, StreamEvent, ToolCall, TurnMeter,
};
pub use text::{is_hidden, printable, relative_inside};

pub use case::{
    BranchSpec, Budget, Case, CheckConclusion, CheckSpec, CommentSpec, CommentsExpect, Expectation,
    FilesExpect, IssueSpec, Limits, ParentSpec, PrExpect, PrSpec, ProblemsExpect,
};
pub use container::{
    CPUS, ContainerSpec, EVAL_IMAGE, EVAL_MOUNT, HostContext, MEMORY, MIN_EVAL_CLI_VERSION,
    PIDS_LIMIT, SpecError, TMPFS, TOKEN_ENV, TOKEN_PREFIX, TokenProblem, cli_version_is_enough,
    image_tag, is_cli_version, is_content_id, is_local_endpoint, parse_token, refuse_agent_context,
};
pub use glob::Glob;
pub use grade::{CaseGrade, CostGrade, Failure, GradeError, Tokens, grade};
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
    BranchEffect, CommentEffect, Effects, Inputs, PrEffect, ProblemEffect, RunRecord, Turn,
    UsageEntry,
};
