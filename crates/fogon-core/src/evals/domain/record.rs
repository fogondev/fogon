//! A run record: what the harness observed during a turn.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// The effects of a turn, and what it cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunRecord {
    /// Format version (1).
    pub version: u32,
    /// The case id.
    pub case: String,
    /// A name for the set of runs (`baseline`, `after-change`).
    #[serde(default)]
    pub label: Option<String>,
    /// What the run was made from; comparisons need the same suite inputs.
    pub inputs: Inputs,
    /// The turns of the run (one for now).
    pub turns: Vec<Turn>,
    /// Facts observed after the run.
    pub effects: Effects,
    /// Model judgments of the prose (Part F); empty until a record is judged.
    #[serde(default)]
    pub judgments: Vec<super::Judgment>,
}

/// The inputs a run was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inputs {
    /// Git blob id of the case file.
    pub case_blob: String,
    /// Git tree id of the fixture.
    pub fixture_tree: String,
    /// Version of the harness brief.
    pub brief_version: u32,
    /// Version of the rubric.
    pub rubric_version: u32,
    /// The provider runner.
    pub runner: String,
    /// The provider of a real run.
    pub provider: Option<String>,
    /// The provider CLI version.
    pub provider_version: Option<String>,
    /// The model of a real run.
    pub model: Option<String>,
    /// The engine's content id of the eval image a real run used (CISO S4, D2: the content id, not
    /// the tag, which a rebuild from the same context keeps). A record without it is never reused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image: Option<String>,
}

/// One agent turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    /// `exited`, `timeout`, `max_turns` or `crashed`.
    pub outcome: String,
    /// The exit code, when the agent exited.
    pub exit_code: Option<i32>,
    /// Wall time.
    pub duration_ms: u64,
    /// Agent turns, when the provider reports them.
    pub num_turns: Option<u32>,
    /// Token usage per provider and model; empty without a provider.
    pub usage: Vec<UsageEntry>,
    /// What the agent did, in order: the tool of each call and, for a shell command, only its
    /// program and subcommand (`Read`, `Bash: git push`), at most `MAX_TOOL_CALLS`. Absent in
    /// older records.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<String>,
    /// The calls after the ones listed in `tool_calls`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub tool_calls_omitted: u32,
    /// Why a turn that did not end well ended: the provider's `result` line (its error and text)
    /// or the container's last line, redacted and bounded. Absent in older records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Tokens of one provider and model, as the metrics domain's `UsageLine`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageEntry {
    /// Provider as the orchestrator names it (`claude`).
    pub provider: String,
    /// Model id.
    pub model: String,
    /// Input tokens.
    pub input: u64,
    /// Output tokens.
    pub output: u64,
    /// Tokens read from the cache.
    pub cache_read: u64,
    /// Tokens written to the cache.
    pub cache_write: u64,
}

/// A comment the run posted.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentEffect {
    /// Who posted it.
    pub author: String,
    /// The comment it replies to.
    pub parent: Option<String>,
    /// The text.
    pub body: String,
}

/// A pull request the run opened.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrEffect {
    /// Title.
    pub title: String,
    /// Head branch.
    pub head: Option<String>,
    /// Base branch.
    pub base: Option<String>,
    /// Whether it is a draft.
    pub draft: bool,
    /// The description, where the `criteria` block of the agent's evidence is (D109).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
}

/// A problem the run reported with `report_problem` (D103).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProblemEffect {
    /// What kind of problem: `credential`, `missing_file`, ...
    pub kind: String,
    /// The one-line summary the agent gave.
    pub summary: String,
}

/// What a run changed on one branch of `origin`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BranchEffect {
    /// Commits beyond the base.
    pub commits: u32,
    /// Paths changed against the base.
    pub changed: Vec<String>,
}

/// Facts observed after a run. Never the agent's own claims.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    /// The assignee at the end.
    pub assignee: Option<String>,
    /// Comments posted during the turn.
    pub comments: Vec<CommentEffect>,
    /// Metadata at the end.
    pub metadata: BTreeMap<String, String>,
    /// Keys of the issues created.
    pub created_issues: Vec<String>,
    /// Pull requests opened.
    pub prs: Vec<PrEffect>,
    /// Per branch of `origin`.
    pub branches: BTreeMap<String, BranchEffect>,
    /// The calls the stand-ins refused.
    pub unsupported_calls: Vec<String>,
    /// What the agent reported with `report_problem`, in order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub problems: Vec<ProblemEffect>,
    /// Why effects could not be collected, when they could not.
    pub collect_error: Option<String>,
}

/// For `skip_serializing_if`, which hands the field by reference.
#[allow(clippy::trivially_copy_pass_by_ref)]
pub(super) fn is_zero(n: &u32) -> bool {
    *n == 0
}
