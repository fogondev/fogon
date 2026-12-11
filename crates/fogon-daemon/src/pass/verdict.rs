//! The final check of an issue's pull requests for The Pass (D102): `GET /v1/issues/{key}/check`.
//! The verdict is the one `fogon check` prints, from the same use case (`final_check`); the daemon
//! only finds the pull requests, reads GitHub through `gh` on a blocking thread, and keeps each
//! answer for one window so The Pass polling does not read GitHub on every request.

use std::time::Instant;

use fogon_core::check::application::{FinalCheck, FinalCheckError, final_check};
use fogon_core::check::domain::Verdict;
use fogon_core::metrics::domain::Snapshot;
use fogon_core::pass::application::{LinkedPrs, LinkedPrsError};
use fogon_core::pass::domain::{Candidate, filter_linked};
use serde_json::{Value, json};
use tokio::time::timeout;

use super::{
    Access, CACHE_KEPT, Deadline, PassFailure, PassHub, blocking, forge, issue_json, key_of,
    log_failure,
};

/// The most verdicts of one issue.
const MAX_VERDICTS: usize = 10;

/// One cached verdict; `None` is a pull request GitHub does not show.
#[derive(Clone)]
pub(super) struct CachedVerdict {
    at: Instant,
    verdict: Option<Verdict>,
}

/// What the check needs of a project besides its repositories.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Judged {
    /// The branch pull requests target.
    pub(crate) base: String,
    /// The project's default done criteria.
    pub(crate) done_criteria: Vec<String>,
}

impl PassHub {
    /// The verdict of one pull request: from the cache while it is fresh, else from GitHub.
    async fn verdict(
        &self,
        gh: &std::path::Path,
        deadline: Deadline,
        candidate: &Candidate,
        judged: &Judged,
    ) -> Result<Option<Verdict>, ()> {
        let key = key_of(&candidate.repo, candidate.number);
        let fresh = self
            .inner()
            .verdicts
            .get(&key)
            .filter(|cached| cached.at.elapsed() <= self.tuning.window)
            .map(|cached| cached.verdict.clone());
        if let Some(verdict) = fresh {
            return Ok(verdict);
        }
        let (path, repo, number) = (gh.to_owned(), candidate.repo.clone(), candidate.number);
        let judged = judged.clone();
        let work = blocking(move |handle| {
            let reader = forge(&path, deadline)?;
            let request = FinalCheck {
                repo: &repo,
                number,
                base: &judged.base,
                done_criteria: &judged.done_criteria,
            };
            match handle.block_on(final_check(&reader, &request)) {
                Ok(verdict) => Some(Some(verdict)),
                Err(FinalCheckError::NotFound) => Some(None),
                Err(FinalCheckError::Github) => {
                    log_failure("final check", &repo, number);
                    None
                }
            }
        });
        let left = deadline.left();
        let read = timeout(left, work).await.ok().flatten().flatten();
        let Some(verdict) = read else {
            return Err(());
        };
        let mut inner = self.inner();
        if inner.verdicts.len() >= CACHE_KEPT {
            let window = self.tuning.window * 5;
            inner
                .verdicts
                .retain(|_, cached| cached.at.elapsed() < window);
        }
        inner.verdicts.insert(
            key,
            CachedVerdict {
                at: Instant::now(),
                verdict: verdict.clone(),
            },
        );
        Ok(verdict)
    }

    /// The final check of one issue, for `GET /v1/issues/{key}/check`.
    pub(crate) async fn check(&self, snapshot: &Snapshot, key: &str) -> Result<Value, PassFailure> {
        let (issue, remote) = snapshot.issue(key).ok_or(PassFailure::NotFound)?;
        let repos = self
            .setup
            .repos_of(&issue.project)
            .ok_or(PassFailure::NotFound)?;
        let judged = self
            .setup
            .judged_of(&issue.project)
            .ok_or(PassFailure::NotFound)?;
        let _slot = timeout(self.tuning.slot_wait, self.slots.clone().acquire_owned())
            .await
            .map_err(|_| PassFailure::Upstream("the orchestrator is busy; try again"))?
            .map_err(|_| PassFailure::State)?;
        let linked = self
            .orchestrator
            .linked(remote)
            .await
            .map_err(|error| match error {
                LinkedPrsError::NotFound => PassFailure::NotFound,
                LinkedPrsError::Failed => {
                    PassFailure::Upstream("the orchestrator could not be read")
                }
            })?;
        let candidates = filter_linked(&linked.rows, &repos);
        let deadline = Deadline::after(self.tuning.deadline);
        let (github, reason, verdicts) = match self.access().await {
            Access::Missing => ("unavailable", Some("gh_missing"), Vec::new()),
            Access::SignedOut => ("unavailable", Some("gh_signed_out"), Vec::new()),
            Access::Ready(gh) => match self
                .verdicts_of(&gh, deadline, &candidates.list, &judged)
                .await
            {
                Some(verdicts) => ("available", None, verdicts),
                None => ("unavailable", Some("github_failed"), Vec::new()),
            },
        };
        Ok(json!({
            "issue": issue_json(issue),
            "github": github,
            "github_reason": reason,
            "verdicts": verdicts,
        }))
    }

    /// The verdicts of the open candidates in order; the first failed read gives `None`.
    async fn verdicts_of(
        &self,
        gh: &std::path::Path,
        deadline: Deadline,
        candidates: &[Candidate],
        judged: &Judged,
    ) -> Option<Vec<Verdict>> {
        let mut verdicts = Vec::new();
        for candidate in candidates
            .iter()
            .filter(|c| !matches!(c.orchestrator_state.as_str(), "merged" | "closed"))
            .take(MAX_VERDICTS)
        {
            if let Some(verdict) = self.verdict(gh, deadline, candidate, judged).await.ok()? {
                verdicts.push(verdict);
            }
        }
        Some(verdicts)
    }
}
