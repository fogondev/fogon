//! GitHub adapter: implements the [`Forge`] port (the reads of `fogon check` and of the pass) with the
//! `gh` CLI, coded against `.fogon/contracts/github.yaml` 1.4.0.
//!
//! Every operation is one `gh api --method GET <path>` run as a process with an argument vector
//! (never a shell), with a clean environment, at the absolute path recorded at install. Fogón never
//! reads the GitHub token: `gh` uses its own session. Owner, repository, SHA and ids are checked
//! before `gh` runs; a call is killed after 60 seconds; a response is read up to 8 MiB; `gh`'s
//! stderr and the response body never reach an error.

mod events;
mod run;

use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::check::application::{Forge, ForgeError};
use fogon_core::check::domain::{
    Annotation, ChangedFile, CheckRun, Comparison, Pull, RequiredCheck, Review,
};
use fogon_core::pass::application::{MergeError, PullMerger};
use serde::Deserialize;

use run::{Call, Gh};

mod stats;

/// Most rules read for a branch; more is an error, never a silent cut.
const MAX_RULES: usize = 100;
/// Pages of check runs read (100 each).
const MAX_PAGES: u32 = 10;
/// Most annotations read for a check run.
const MAX_ANNOTATIONS: usize = 50;
/// The largest id GitHub returns as a JSON number.
const MAX_ID: u64 = 1 << 53;

/// Why the adapter cannot be built.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GhError {
    /// The `gh` path is not absolute, does not exist or is not executable.
    #[error("gh must be an absolute path to an executable file")]
    NotUsable,
}

/// The `gh` backend of the [`Forge`] port.
#[derive(Debug, Clone)]
pub struct GhForge {
    pub(crate) gh: Gh,
}

impl GhForge {
    /// An adapter that runs the `gh` at `path`.
    ///
    /// # Errors
    /// [`GhError::NotUsable`] when `path` is not an absolute path to an executable file.
    pub fn new(path: PathBuf) -> Result<Self, GhError> {
        Gh::new(path)
            .map(|gh| Self { gh })
            .ok_or(GhError::NotUsable)
    }

    /// The same adapter with another per-call timeout (tests use a short one).
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.gh.timeout = timeout;
        self
    }

    fn call(&self, path: &str) -> Result<Vec<u8>, Call> {
        self.gh.get(path)
    }

    fn read<T: for<'de> Deserialize<'de>>(&self, path: &str) -> Result<Option<T>, ForgeError> {
        match self.call(path) {
            Ok(body) => serde_json::from_slice(&body)
                .map(Some)
                .map_err(|_| ForgeError),
            Err(Call::NotFound) => Ok(None),
            Err(_) => Err(ForgeError),
        }
    }
}

fn name_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `owner/repo` as `(owner, repo)`, each `[A-Za-z0-9._-]{1,100}`.
pub(crate) fn split_repo(repo: &str) -> Result<(&str, &str), ForgeError> {
    match repo.split_once('/') {
        Some((owner, name)) if name_ok(owner) && name_ok(name) => Ok((owner, name)),
        _ => Err(ForgeError),
    }
}

fn sha_ok(sha: &str) -> bool {
    sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A commit as a verdict writes it: 7 to 40 lowercase hex characters.
fn short_sha_ok(sha: &str) -> bool {
    (7..=40).contains(&sha.len()) && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// A branch name as one path segment: every byte outside the unreserved set is `%XX`.
fn encode_branch(branch: &str) -> Result<String, ForgeError> {
    if branch.is_empty() || branch.len() > 255 || branch == "." || branch == ".." {
        return Err(ForgeError);
    }
    let mut out = String::new();
    for b in branch.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push('%');
            out.push(char::from(HEX[usize::from(b >> 4)]));
            out.push(char::from(HEX[usize::from(b & 15)]));
        }
    }
    Ok(out)
}

#[derive(Deserialize)]
struct PullRow {
    state: String,
    #[serde(default)]
    merged: bool,
    mergeable: Option<bool>,
    mergeable_state: Option<String>,
    title: Option<String>,
    body: Option<String>,
    head: RefRow,
    base: RefRow,
}

#[derive(Deserialize)]
struct ReviewRow {
    id: u64,
    user: Option<UserRow>,
    state: String,
}

#[derive(Deserialize)]
struct UserRow {
    id: Option<u64>,
}

#[derive(Deserialize)]
struct RefRow {
    r#ref: String,
    sha: String,
    repo: Option<RepoRow>,
}

#[derive(Deserialize)]
struct RepoRow {
    full_name: String,
}

#[derive(Deserialize)]
struct RuleRow {
    r#type: String,
    parameters: Option<RuleParameters>,
}

#[derive(Deserialize)]
struct RuleParameters {
    required_status_checks: Option<Vec<RequiredRow>>,
}

#[derive(Deserialize)]
struct RequiredRow {
    context: String,
    integration_id: Option<u64>,
}

#[derive(Deserialize)]
struct CheckRunsPage {
    total_count: u64,
    check_runs: Vec<CheckRunRow>,
}

#[derive(Deserialize)]
struct CheckRunRow {
    id: u64,
    name: String,
    status: String,
    conclusion: Option<String>,
    details_url: Option<String>,
    app: Option<AppRow>,
}

#[derive(Deserialize)]
struct AppRow {
    id: Option<u64>,
    slug: Option<String>,
}

#[derive(Deserialize)]
struct AnnotationRow {
    annotation_level: Option<String>,
    path: Option<String>,
    start_line: Option<u64>,
    message: Option<String>,
}

/// A comparison as GitHub sends it: only what the reviews-only rule reads.
#[derive(Deserialize)]
struct CompareRow {
    #[serde(default)]
    status: String,
    files: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct FileRow {
    filename: String,
    previous_filename: Option<String>,
}

/// The files of a comparison; `None` unless `files` is an array of well-formed entries.
fn changed_files(files: Option<serde_json::Value>) -> Option<Vec<ChangedFile>> {
    let serde_json::Value::Array(rows) = files? else {
        return None;
    };
    rows.into_iter()
        .map(|row| {
            let row: FileRow = serde_json::from_value(row).ok()?;
            Some(ChangedFile {
                filename: row.filename,
                previous_filename: row.previous_filename,
            })
        })
        .collect()
}

impl GhForge {
    /// The comparison of `base` (7 to 40 hex characters, as a gate's verdict names a commit) and
    /// `head` (40), for the pass's "changed after the checks" notice. The same read as
    /// [`Forge::compare`]: `None` when GitHub does not know one of the commits.
    ///
    /// # Errors
    /// [`ForgeError`] when a commit is malformed or the read fails.
    pub fn changes_since(
        &self,
        repo: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<Comparison>, ForgeError> {
        if !short_sha_ok(base) || !sha_ok(head) {
            return Err(ForgeError);
        }
        self.read_comparison(repo, base, head)
    }

    fn read_comparison(
        &self,
        repo: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<Comparison>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let path = format!("repos/{owner}/{name}/compare/{base}...{head}?per_page=1");
        match self.call(&path) {
            Ok(body) => Ok(Some(match serde_json::from_slice::<CompareRow>(&body) {
                Ok(row) => Comparison {
                    status: row.status,
                    files: changed_files(row.files),
                },
                // A body that does not parse is never reviews-only.
                Err(_) => Comparison {
                    status: String::new(),
                    files: None,
                },
            })),
            Err(Call::NotFound) => Ok(None),
            Err(Call::Failed) => Err(ForgeError),
        }
    }
}

#[async_trait]
impl Forge for GhForge {
    async fn compare(
        &self,
        repo: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<Comparison>, ForgeError> {
        split_repo(repo)?;
        if !sha_ok(base) || !sha_ok(head) {
            return Err(ForgeError);
        }
        self.read_comparison(repo, base, head)
    }

    async fn pull(&self, repo: &str, number: u64) -> Result<Option<Pull>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        if !(1..MAX_ID).contains(&number) {
            return Err(ForgeError);
        }
        let row: Option<PullRow> = self.read(&format!("repos/{owner}/{name}/pulls/{number}"))?;
        Ok(row.map(|row| Pull {
            state: row.state,
            merged: row.merged,
            head_ref: row.head.r#ref,
            head_sha: row.head.sha,
            head_repo: row.head.repo.map(|r| r.full_name),
            base_ref: row.base.r#ref,
            base_repo: row.base.repo.map(|r| r.full_name),
            mergeable: row.mergeable,
            mergeable_state: row.mergeable_state,
            title: row.title,
            body: row.body,
        }))
    }

    async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        if !(1..MAX_ID).contains(&number) {
            return Err(ForgeError);
        }
        let mut reviews = Vec::new();
        for page in 1..=MAX_PAGES {
            let path =
                format!("repos/{owner}/{name}/pulls/{number}/reviews?per_page=100&page={page}");
            let Some(rows): Option<Vec<ReviewRow>> = self.read(&path)? else {
                return Err(ForgeError);
            };
            let last = rows.len() < 100;
            reviews.extend(rows.into_iter().map(|row| Review {
                id: row.id,
                user_id: row.user.and_then(|user| user.id),
                state: row.state,
            }));
            if last {
                return Ok(reviews);
            }
        }
        // Ten full pages: the newest reviews are on a page never read, so nothing is decided.
        Err(ForgeError)
    }

    async fn required_checks(
        &self,
        repo: &str,
        branch: &str,
    ) -> Result<Vec<RequiredCheck>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        let branch = encode_branch(branch)?;
        let path = format!("repos/{owner}/{name}/rules/branches/{branch}?per_page=100");
        let rules: Vec<RuleRow> = self.read(&path)?.unwrap_or_default();
        if rules.len() > MAX_RULES {
            return Err(ForgeError);
        }
        let mut required: Vec<RequiredCheck> = Vec::new();
        let checks = rules
            .into_iter()
            .filter(|rule| rule.r#type == "required_status_checks")
            .filter_map(|rule| rule.parameters?.required_status_checks)
            .flatten();
        for check in checks {
            let check = RequiredCheck {
                context: check.context,
                integration_id: check.integration_id,
            };
            if !required.contains(&check) {
                required.push(check);
            }
        }
        Ok(required)
    }

    async fn check_runs(&self, repo: &str, sha: &str) -> Result<Vec<CheckRun>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        if !sha_ok(sha) {
            return Err(ForgeError);
        }
        let mut runs = Vec::new();
        for page in 1..=MAX_PAGES {
            let path =
                format!("repos/{owner}/{name}/commits/{sha}/check-runs?per_page=100&page={page}");
            let Some(body): Option<CheckRunsPage> = self.read(&path)? else {
                return Err(ForgeError);
            };
            let empty = body.check_runs.is_empty();
            runs.extend(body.check_runs.into_iter().map(|row| CheckRun {
                id: row.id,
                name: row.name,
                status: row.status,
                conclusion: row.conclusion,
                details_url: row.details_url,
                app_id: row.app.as_ref().and_then(|a| a.id),
                app_slug: row.app.and_then(|a| a.slug),
            }));
            if empty || runs.len() as u64 >= body.total_count {
                return Ok(runs);
            }
        }
        // Cut after 1000 runs: a required check could be among the rest, so nothing is decided.
        Err(ForgeError)
    }

    async fn annotations(&self, repo: &str, check_run: u64) -> Result<Vec<Annotation>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        if !(1..MAX_ID).contains(&check_run) {
            return Err(ForgeError);
        }
        let path = format!("repos/{owner}/{name}/check-runs/{check_run}/annotations?per_page=50");
        let rows: Vec<AnnotationRow> = self.read(&path)?.unwrap_or_default();
        Ok(rows
            .into_iter()
            .take(MAX_ANNOTATIONS)
            .map(|row| Annotation {
                level: row.annotation_level.unwrap_or_default(),
                path: row.path,
                start_line: row.start_line,
                message: row.message.unwrap_or_default(),
            })
            .collect())
    }

    async fn job_log(&self, repo: &str, job: u64) -> Result<Option<String>, ForgeError> {
        let (owner, name) = split_repo(repo)?;
        if !(1..MAX_ID).contains(&job) {
            return Err(ForgeError);
        }
        match self
            .gh
            .get_log(&format!("repos/{owner}/{name}/actions/jobs/{job}/logs"))
        {
            Ok(body) => Ok(Some(String::from_utf8_lossy(&body).into_owned())),
            Err(Call::NotFound) => Ok(None),
            Err(Call::Failed) => Err(ForgeError),
        }
    }
}

#[async_trait]
impl PullMerger for GhForge {
    async fn merge(&self, repo: &str, number: u64, head_sha: &str) -> Result<(), MergeError> {
        let (owner, name) = split_repo(repo).map_err(|_| MergeError)?;
        if !(1..MAX_ID).contains(&number) || !sha_ok(head_sha) {
            return Err(MergeError);
        }
        let url = format!("https://github.com/{owner}/{name}/pull/{number}");
        self.gh.merge(&url, head_sha).map_err(|_| MergeError)
    }
}
