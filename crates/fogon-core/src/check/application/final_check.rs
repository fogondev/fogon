//! The final check use case (D102): reads one pull request through the [`Forge`] and judges it.
//! One read, no waiting: `fogon check --wait` reads again, and fogond caches.

use super::{Forge, ForgeError};
use crate::check::domain::{Judging, LogRead, Verdict, judge, log_jobs, needs_logs};

/// What to check.
#[derive(Debug, Clone, Copy)]
pub struct FinalCheck<'a> {
    /// `owner/name` of the repository the pull request is in.
    pub repo: &'a str,
    /// The pull request number.
    pub number: u64,
    /// The branch it must target.
    pub base: &'a str,
    /// The project's default done criteria, in order (`DC1` is the first).
    pub done_criteria: &'a [String],
}

/// Why there is no verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FinalCheckError {
    /// GitHub does not show the pull request.
    #[error("the pull request does not exist")]
    NotFound,
    /// A read of GitHub failed.
    #[error("GitHub could not be read")]
    Github,
}

impl From<ForgeError> for FinalCheckError {
    fn from(_: ForgeError) -> Self {
        Self::Github
    }
}

/// Judges the pull request once.
///
/// # Errors
/// [`FinalCheckError`] when the pull request does not exist or a read of GitHub failed.
pub async fn final_check<F: Forge + ?Sized>(
    forge: &F,
    request: &FinalCheck<'_>,
) -> Result<Verdict, FinalCheckError> {
    let FinalCheck {
        repo,
        number,
        base,
        done_criteria,
    } = *request;
    let pull = forge
        .pull(repo, number)
        .await?
        .ok_or(FinalCheckError::NotFound)?;
    let required = forge.required_checks(repo, &pull.base_ref).await?;
    let runs = forge.check_runs(repo, &pull.head_sha).await?;
    let mut texts: Vec<Option<String>> = Vec::new();
    if needs_logs(&pull) {
        for job in log_jobs(&required, &runs) {
            texts.push(forge.job_log(repo, job).await?);
        }
    }
    let logs: Vec<LogRead<'_>> = texts
        .iter()
        .map(|text| text.as_deref().map_or(LogRead::Unreadable, LogRead::Text))
        .collect();
    Ok(judge(&Judging {
        repo,
        number,
        base,
        pull: &pull,
        required: &required,
        runs: &runs,
        done_criteria,
        logs: &logs,
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;

    use super::*;
    use crate::check::application::Forge;
    use crate::check::domain::{
        Annotation, CheckRun, Comparison, Outcome, Pull, RequiredCheck, Review,
    };

    struct Fake {
        pull: Option<Pull>,
        fail: bool,
        runs: Vec<CheckRun>,
        log: Option<String>,
        log_reads: Mutex<u32>,
    }

    #[async_trait]
    impl Forge for Fake {
        async fn pull(&self, _: &str, _: u64) -> Result<Option<Pull>, ForgeError> {
            if self.fail {
                return Err(ForgeError);
            }
            Ok(self.pull.clone())
        }
        async fn required_checks(
            &self,
            _: &str,
            _: &str,
        ) -> Result<Vec<RequiredCheck>, ForgeError> {
            Ok(vec![RequiredCheck {
                context: "test".into(),
                integration_id: None,
            }])
        }
        async fn check_runs(&self, _: &str, _: &str) -> Result<Vec<CheckRun>, ForgeError> {
            Ok(self.runs.clone())
        }
        async fn annotations(&self, _: &str, _: u64) -> Result<Vec<Annotation>, ForgeError> {
            Ok(Vec::new())
        }
        async fn job_log(&self, _: &str, _: u64) -> Result<Option<String>, ForgeError> {
            *self.log_reads.lock().unwrap() += 1;
            Ok(self.log.clone())
        }
        async fn compare(
            &self,
            _: &str,
            _: &str,
            _: &str,
        ) -> Result<Option<Comparison>, ForgeError> {
            Ok(None)
        }
        async fn reviews(&self, _: &str, _: u64) -> Result<Vec<Review>, ForgeError> {
            Ok(Vec::new())
        }
    }

    fn fake(body: &str, log: Option<&str>) -> Fake {
        Fake {
            pull: Some(Pull {
                state: "open".into(),
                merged: false,
                head_ref: "fogon/x".into(),
                head_sha: "b".repeat(40),
                head_repo: Some("o/r".into()),
                base_ref: "develop".into(),
                base_repo: Some("o/r".into()),
                mergeable: Some(true),
                mergeable_state: Some("clean".into()),
                title: Some("T".into()),
                body: Some(body.into()),
            }),
            fail: false,
            runs: vec![CheckRun {
                id: 1,
                name: "test".into(),
                status: "completed".into(),
                conclusion: Some("success".into()),
                details_url: Some("https://github.com/o/r/actions/runs/10/job/11".into()),
                app_id: Some(15368),
                app_slug: Some("github-actions".into()),
            }],
            log: log.map(str::to_owned),
            log_reads: Mutex::new(0),
        }
    }

    async fn run(forge: &Fake) -> Result<Verdict, FinalCheckError> {
        let request = FinalCheck {
            repo: "o/r",
            number: 3,
            base: "develop",
            done_criteria: &[],
        };
        final_check(forge, &request).await
    }

    #[tokio::test]
    async fn it_reads_the_job_logs_only_when_a_test_is_named() {
        let log = "     Starting 1 tests across 1 binaries\n        PASS [   0.1s] a b\n     Summary [   0.1s] 1 tests run: 1 passed, 0 skipped\n";
        let by_test = fake("```criteria\n- ac: AC1\n  test: a b\n```", Some(log));
        let verdict = run(&by_test).await.unwrap();
        assert_eq!(verdict.outcome, Outcome::Pass, "{:?}", verdict.problems);
        assert_eq!(*by_test.log_reads.lock().unwrap(), 1);
        let by_check = fake("```criteria\n- ac: AC1\n  check: test\n```", None);
        assert_eq!(run(&by_check).await.unwrap().outcome, Outcome::Pass);
        assert_eq!(*by_check.log_reads.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn it_says_when_the_pull_is_missing_or_github_fails() {
        let mut missing = fake("", None);
        missing.pull = None;
        assert_eq!(run(&missing).await.unwrap_err(), FinalCheckError::NotFound);
        let mut broken = fake("", None);
        broken.fail = true;
        assert_eq!(run(&broken).await.unwrap_err(), FinalCheckError::Github);
    }
}
