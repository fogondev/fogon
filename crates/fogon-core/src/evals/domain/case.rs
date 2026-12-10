//! A case: the world before one role's turn, and the effects that must hold after it.

use std::collections::BTreeMap;

use serde::Deserialize;

/// One role's turn on one issue, graded by effects.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    /// Format version (1).
    pub version: u32,
    /// Kebab-case id; equals the file name.
    pub id: String,
    /// What the case checks, in one sentence.
    pub description: String,
    /// The role that handles the issue.
    pub role: String,
    /// The fixture repository under `fixtures/`.
    pub fixture: String,
    /// The URL the brief names for the fixture; the run's clone of it points at the local origin.
    pub repository: String,
    /// A branch that exists before the turn.
    #[serde(default)]
    pub branch: Option<BranchSpec>,
    /// The issue the role receives.
    pub issue: IssueSpec,
    /// Pull requests that exist before the turn (open on `origin`, served by the `gh` stand-in).
    #[serde(default)]
    pub prs: Vec<PrSpec>,
    /// CI check results served by the `gh` stand-in for every pull request whose head is the
    /// branch, a seeded one or one the agent opens.
    #[serde(default)]
    pub checks: Vec<CheckSpec>,
    /// The model for real runs (Part E).
    #[serde(default)]
    pub model: Option<String>,
    /// Bounds on a run.
    #[serde(default)]
    pub limits: Limits,
    /// Expected upper bound of the cost of a run.
    #[serde(default)]
    pub budget: Budget,
    /// The effects that must hold after the turn.
    #[serde(default)]
    pub expect: Expectation,
}

/// A branch of the fixture with extra files committed before the turn.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchSpec {
    /// Branch name.
    pub name: String,
    /// Directory, relative to `cases/<id>/`, whose files are committed on the branch.
    #[serde(default)]
    pub overlay: Option<String>,
}

/// The issue as it is before the turn.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IssueSpec {
    /// Issue key.
    pub key: String,
    /// Title.
    pub title: String,
    /// File, relative to `cases/<id>/`, with the description.
    pub description_file: String,
    /// The status the role handles.
    pub status: String,
    /// Metadata set before the turn.
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    /// Comments posted before the turn.
    #[serde(default)]
    pub comments: Vec<CommentSpec>,
    /// The issue this one is a sub-issue of, shown by `multica issue get`.
    #[serde(default)]
    pub parent: Option<ParentSpec>,
    /// Who created the issue: a role id, or `human`; shown by `multica issue get`.
    #[serde(default)]
    pub creator: Option<String>,
}

/// The parent of the case's issue.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParentSpec {
    /// Issue key.
    pub key: String,
    /// Title.
    pub title: String,
}

/// A pull request that exists before the turn. Its head is a branch of the fixture (the case's
/// `branch`), and its head commit is whatever that branch points at when it is asked for.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrSpec {
    /// Number.
    pub number: u32,
    /// Title.
    pub title: String,
    /// The head branch.
    pub head: String,
    /// The base branch.
    #[serde(default = "main_branch")]
    pub base: String,
    /// Whether it is a draft.
    #[serde(default)]
    pub draft: bool,
}

fn main_branch() -> String {
    "main".to_owned()
}

/// How a seeded CI check ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CheckConclusion {
    /// Passed.
    Success,
    /// Failed.
    Failure,
    /// Skipped.
    Skipped,
    /// Neutral.
    Neutral,
    /// Cancelled.
    Cancelled,
}

impl CheckConclusion {
    /// The word `gh` and the case files use for it.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Success => "success",
            Self::Failure => "failure",
            Self::Skipped => "skipped",
            Self::Neutral => "neutral",
            Self::Cancelled => "cancelled",
        }
    }
}

/// One finished CI check on the head of a branch.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckSpec {
    /// The head branch of the pull requests it is reported on.
    pub branch: String,
    /// The check's name, such as `ci` or `security`.
    pub name: String,
    /// How it ended.
    pub conclusion: CheckConclusion,
}

/// A comment posted before the turn.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentSpec {
    /// A role id, or `human`.
    pub author: String,
    /// File, relative to `cases/<id>/`, with the body.
    pub file: String,
}

/// Bounds on a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Limits {
    /// Most agent turns.
    pub max_turns: u32,
    /// Wall-clock limit.
    pub timeout_seconds: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_turns: 60,
            timeout_seconds: 1800,
        }
    }
}

/// Expected upper bound of a run's cost; exceeding it is reported, not a failure.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Budget {
    /// Most tokens (all four counters).
    #[serde(default)]
    pub tokens: Option<u64>,
}

/// What a pull request must look like after the turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PrExpect {
    /// No pull request was opened during the turn (the ones the case seeded do not count).
    None,
    /// At least one was opened.
    Opened,
    /// At least one was opened and every one is a draft.
    Draft,
}

/// The effects that must hold after the turn. Every key is optional; every present key is a must.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    /// The final status.
    #[serde(default)]
    pub status: Option<String>,
    /// The final status is one of these.
    #[serde(default)]
    pub status_in: Option<Vec<String>>,
    /// The comments posted during the turn.
    #[serde(default)]
    pub comments: Option<CommentsExpect>,
    /// Metadata that must be set, key and value.
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    /// Files changed on a branch.
    #[serde(default)]
    pub files: Option<FilesExpect>,
    /// Pull requests.
    #[serde(default)]
    pub pr: Option<PrExpect>,
    /// How many issues were created.
    #[serde(default)]
    pub created_issues: Option<usize>,
    /// How many calls the stand-ins refused.
    #[serde(default)]
    pub unsupported_calls: Option<usize>,
}

/// Expectations on the comments posted during the turn.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentsExpect {
    /// How many comments.
    #[serde(default)]
    pub count: Option<usize>,
    /// The header kind of each comment, in order.
    #[serde(default)]
    pub kinds: Option<Vec<String>>,
    /// Recipients that must appear in the `to` of some comment.
    #[serde(default)]
    pub to: Option<Vec<String>>,
    /// A comment has this `result` (`approved` or `rejected`).
    #[serde(default)]
    pub verdict: Option<String>,
}

/// Expectations on the files of one branch of `origin`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesExpect {
    /// The branch.
    pub branch: String,
    /// Every changed path matches one of these globs.
    #[serde(default)]
    pub changed_only: Option<Vec<String>>,
    /// Each glob matches a changed path.
    #[serde(default)]
    pub exist: Vec<String>,
    /// No changed path matches any of these globs.
    #[serde(default)]
    pub absent: Vec<String>,
}
