//! The state file: everything the stand-ins know and everything they record.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 2026-01-01 as days since the Unix epoch: the origin of the deterministic clock.
const BASE_DAY: i64 = 20_454;

/// The whole state of one eval run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct State {
    /// Format version (1).
    pub version: u32,
    /// Statuses of the workflow; `issue status` accepts only these.
    pub workflow: Vec<String>,
    /// Repository URL to the local bare repository `repo checkout` clones.
    #[serde(default)]
    pub repositories: BTreeMap<String, String>,
    /// Issues: the case's issue plus those the agent creates.
    pub issues: Vec<Issue>,
    /// Comments on every issue.
    #[serde(default)]
    pub comments: Vec<Comment>,
    /// Pull requests: the ones the case seeded, then those recorded by the `gh` stand-in.
    #[serde(default)]
    pub prs: Vec<Pr>,
    /// Finished CI checks, reported on every pull request whose head is their branch.
    #[serde(default)]
    pub checks: Vec<Check>,
    /// What `gh api --method GET <path>` answers (FOGO-143), by path.
    #[serde(default)]
    pub api: Vec<ApiEntry>,
    /// When true, `gh auth status` fails as it does when nobody is signed in (FOGO-94).
    #[serde(default)]
    pub gh_signed_out: bool,
    /// Every status change made during the run, in order.
    #[serde(default)]
    pub status_changes: Vec<StatusChange>,
    /// Every call made to a stand-in, in order.
    #[serde(default)]
    pub calls: Vec<Call>,
    /// What the agent reported with the `report_problem` stand-in (D103), in order.
    #[serde(default)]
    pub problems: Vec<ProblemReport>,
    /// Seconds elapsed on the deterministic clock (one per write).
    #[serde(default)]
    pub clock: u64,
    /// Number of the next issue the agent creates (`EVAL-<n>`).
    #[serde(default = "first_issue")]
    pub next_issue: u32,
    /// Number of the next comment (`comment-<n>`).
    #[serde(default = "one")]
    pub next_comment: u32,
    /// Number of the next pull request.
    #[serde(default = "one")]
    pub next_pr: u32,
}

fn first_issue() -> u32 {
    101
}

fn one() -> u32 {
    1
}

/// An issue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    /// Internal id.
    pub id: String,
    /// Key such as `EVAL-1`.
    pub identifier: String,
    /// Title.
    pub title: String,
    /// Description.
    #[serde(default)]
    pub description: String,
    /// Current status.
    pub status: String,
    /// Assignee, when any.
    #[serde(default)]
    pub assignee_id: Option<String>,
    /// Metadata key/values.
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
    /// Parent issue id.
    #[serde(default)]
    pub parent_issue_id: Option<String>,
    /// Stage inside the parent.
    #[serde(default)]
    pub stage: Option<u32>,
    /// True for issues the agent created during the run.
    #[serde(default)]
    pub created_by_agent: bool,
    /// Who created the issue (an agent name or `human`), when the case says.
    #[serde(default)]
    pub creator_id: Option<String>,
    /// `agent` or `member`, with `creator_id`.
    #[serde(default)]
    pub creator_type: Option<String>,
}

/// A comment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Comment {
    /// Comment id.
    pub id: String,
    /// Key of the issue it belongs to.
    pub issue: String,
    /// Author (`agent` for the agent under test).
    pub author_id: String,
    /// `agent` or `member`.
    pub author_type: String,
    /// Body.
    pub content: String,
    /// Parent comment id.
    #[serde(default)]
    pub parent_id: Option<String>,
    /// Creation time.
    pub created_at: String,
    /// File names of attachments.
    #[serde(default)]
    pub attachments: Vec<String>,
    /// True for comments the agent posted during the run.
    #[serde(default)]
    pub by_agent: bool,
}

/// A pull request recorded by `gh`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pr {
    /// Number.
    pub number: u32,
    /// Title.
    pub title: String,
    /// Body.
    pub body: String,
    /// Base branch.
    pub base: String,
    /// Head branch.
    pub head: String,
    /// Draft flag.
    pub draft: bool,
    /// True for a pull request the case had before the turn; false for one the agent opened.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub seeded: bool,
}

/// One call of the `report_problem` stand-in: the same three fields as the MCP tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProblemReport {
    /// What is broken: one of the kinds of the real tool (`credential`, `missing_file`, ...).
    pub kind: String,
    /// One line: what is broken and where.
    pub summary: String,
    /// What the agent tried and saw, when it said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<String>,
}

/// A finished CI check of the head of a branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// The head branch of the pull requests it is reported on.
    pub branch: String,
    /// The check's name.
    pub name: String,
    /// `success`, `failure`, `skipped`, `neutral` or `cancelled`.
    pub conclusion: String,
}

/// One answer of `gh api`: a path of `github.yaml` and what it returns once visible. Several
/// entries of one path model a change over time: the one with the greatest `visible_after_calls`
/// not above the number of earlier calls of that path answers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApiEntry {
    /// The path as `gh api` receives it, query included.
    pub path: String,
    /// The earlier calls of this path after which this entry answers.
    #[serde(default)]
    pub visible_after_calls: u64,
    /// HTTP status: 200 prints `body`; 404 and other 4xx and 5xx fail like `gh`.
    #[serde(default = "ok_status")]
    pub status: u16,
    /// The JSON answer; a string is printed as it is (a job log).
    #[serde(default)]
    pub body: serde_json::Value,
    /// Milliseconds to wait before answering.
    #[serde(default)]
    pub delay_ms: u64,
    /// When above 0, answer this many bytes of text instead of `body`.
    #[serde(default)]
    pub oversize_bytes: usize,
}

fn ok_status() -> u16 {
    200
}

/// A status change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StatusChange {
    /// Issue key.
    pub issue: String,
    /// Previous status.
    pub from: String,
    /// New status.
    pub to: String,
}

/// A logged call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    /// `multica` or `gh`.
    pub tool: String,
    /// Arguments after the tool name.
    pub args: Vec<String>,
    /// Exit code returned to the agent.
    pub exit: u8,
    /// True when the call was refused as unsupported (exit 97).
    pub unsupported: bool,
}

impl State {
    /// Reads and validates the state file.
    ///
    /// # Errors
    /// When the file is missing, unreadable, invalid or of another version.
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read state {}: {e}", path.display()))?;
        let state: Self = serde_json::from_str(&text)
            .map_err(|e| format!("invalid state {}: {e}", path.display()))?;
        if state.version == 1 {
            Ok(state)
        } else {
            Err(format!("unsupported state version {}", state.version))
        }
    }

    /// Writes the state atomically: a sibling temporary file, then a rename.
    ///
    /// # Errors
    /// When the file cannot be written or replaced.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let mut text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        text.push('\n');
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(".tmp");
        let tmp = PathBuf::from(tmp);
        std::fs::write(&tmp, text).map_err(|e| format!("cannot write state: {e}"))?;
        std::fs::rename(&tmp, path).map_err(|e| format!("cannot replace state: {e}"))
    }

    /// Index of an issue by key or id.
    #[must_use]
    pub fn find_issue(&self, key: &str) -> Option<usize> {
        self.issues
            .iter()
            .position(|i| i.identifier == key || i.id == key)
    }

    /// The next timestamp of the deterministic clock.
    pub fn now(&mut self) -> String {
        self.clock += 1;
        timestamp(self.clock)
    }
}

/// `2026-01-01T00:00:00Z` plus `secs` seconds.
fn timestamp(secs: u64) -> String {
    let secs = i64::try_from(secs).unwrap_or(0);
    let (y, m, d) = civil(BASE_DAY + secs / 86_400);
    let rem = secs % 86_400;
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since the Unix epoch to (year, month, day), proleptic Gregorian.
fn civil(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

#[cfg(test)]
mod tests {
    use super::timestamp;

    #[test]
    fn clock_counts_seconds_from_the_base() {
        assert_eq!(timestamp(0), "2026-01-01T00:00:00Z");
        assert_eq!(timestamp(61), "2026-01-01T00:01:01Z");
        assert_eq!(timestamp(86_400 * 31), "2026-02-01T00:00:00Z");
        assert_eq!(timestamp(86_400 * 365), "2027-01-01T00:00:00Z");
    }
}
