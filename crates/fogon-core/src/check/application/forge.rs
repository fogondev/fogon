use async_trait::async_trait;

use crate::check::domain::{Annotation, CheckRun, Comparison, Pull, RequiredCheck, Review};

/// Why a read of GitHub gave no answer. Never carries GitHub's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("GitHub could not be read")]
pub struct ForgeError;

/// GitHub's reads of the check (`.fogon/contracts/github.yaml`). `repo` is `owner/repo`.
#[async_trait]
pub trait Forge: Send + Sync {
    /// The pull request, or `None` when it does not exist.
    async fn pull(&self, repo: &str, number: u64) -> Result<Option<Pull>, ForgeError>;
    /// The required checks of the rules that apply to `branch`.
    async fn required_checks(
        &self,
        repo: &str,
        branch: &str,
    ) -> Result<Vec<RequiredCheck>, ForgeError>;
    /// Every check run of a commit.
    async fn check_runs(&self, repo: &str, sha: &str) -> Result<Vec<CheckRun>, ForgeError>;
    /// The annotations of one check run (at most 50).
    async fn annotations(&self, repo: &str, check_run: u64) -> Result<Vec<Annotation>, ForgeError>;
    /// The plain-text log of a GitHub Actions job, up to 4 MiB; `None` when expired or not
    /// available.
    async fn job_log(&self, repo: &str, job: u64) -> Result<Option<String>, ForgeError>;
    /// The comparison of `base` and `head` (both 40-character SHAs); `None` when GitHub does
    /// not know one of them. Read only to apply the reviews-only rule (D84).
    async fn compare(
        &self,
        repo: &str,
        base: &str,
        head: &str,
    ) -> Result<Option<Comparison>, ForgeError>;
    /// The reviews of a pull request, every page (at most 1,000).
    async fn reviews(&self, repo: &str, number: u64) -> Result<Vec<Review>, ForgeError>;
}
