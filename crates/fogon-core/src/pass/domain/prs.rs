//! Which linked pull requests the pass acts on (FOGO-94 Decision 5). Multica links a PR by
//! title, branch or by hand, so a row can name any repository, a fork or hostile text. Only the
//! project's own repositories count, the URL is rebuilt from validated parts, and GitHub confirms
//! the head repository before a PR is shown.

use std::collections::BTreeSet;

use crate::workflow::domain::ci_gate::Pull;

/// The most pull requests shown for one issue.
pub const MAX_SHOWN: usize = 20;
/// The largest number GitHub returns as a JSON number.
const MAX_NUMBER: u64 = (1 << 53) - 1;

/// A row of the orchestrator's list of linked pull requests, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedRow {
    /// The code host, for example `github`.
    pub provider: String,
    /// The repository owner.
    pub owner: String,
    /// The repository name.
    pub name: String,
    /// The pull request number.
    pub number: u64,
    /// The orchestrator's state for it (`open`, `closed`, `merged`).
    pub state: String,
}

/// A linked pull request that passed the checks that need no GitHub.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// `owner/name` as the project's configuration spells it.
    pub repo: String,
    /// The pull request number.
    pub number: u64,
    /// The orchestrator's state for it.
    pub orchestrator_state: String,
}

/// The candidates, ordered by repository then number, and how many rows were dropped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Candidates {
    /// Rows that may be shown once GitHub confirms them.
    pub list: Vec<Candidate>,
    /// Rows dropped: other provider, other repository, invalid parts, duplicates.
    pub ignored: usize,
}

fn part_ok(text: &str) -> bool {
    (1..=100).contains(&text.len())
        && text != "."
        && text != ".."
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// `owner/name` of a `factory.yaml` repository URL on github.com (`https://github.com/o/r`, with
/// or without `.git` or a trailing `/`); `None` for any other host, shape or characters.
#[must_use]
pub fn github_repo(url: &str) -> Option<String> {
    let url = crate::shared::domain::normalize_repo_url(url);
    let path = url.strip_prefix("https://github.com/")?;
    let (owner, name) = path.split_once('/')?;
    (part_ok(owner) && part_ok(name)).then(|| format!("{owner}/{name}"))
}

/// Keeps the rows that are GitHub pull requests of one of the project's `repos` (`owner/name`,
/// compared case-insensitively), valid and not repeated, ordered by repository then number.
#[must_use]
pub fn filter_linked(rows: &[LinkedRow], repos: &[String]) -> Candidates {
    let mut kept: BTreeSet<(String, u64)> = BTreeSet::new();
    let mut list = Vec::new();
    let mut ignored = 0;
    for row in rows {
        let found = (row.provider == "github"
            && part_ok(&row.owner)
            && part_ok(&row.name)
            && (1..=MAX_NUMBER).contains(&row.number))
        .then(|| {
            let linked = format!("{}/{}", row.owner, row.name);
            repos.iter().find(|repo| repo.eq_ignore_ascii_case(&linked))
        })
        .flatten();
        match found {
            Some(repo) if kept.insert((repo.to_ascii_lowercase(), row.number)) => {
                list.push(Candidate {
                    repo: repo.clone(),
                    number: row.number,
                    orchestrator_state: row.state.clone(),
                });
            }
            _ => ignored += 1,
        }
    }
    list.sort_by(|a, b| {
        (a.repo.to_ascii_lowercase(), a.number).cmp(&(b.repo.to_ascii_lowercase(), b.number))
    });
    Candidates { list, ignored }
}

/// Whether GitHub says the pull request lives in `repo` entirely: its head and its base are both
/// that repository (no fork, no deleted fork). This is the rule the CI gate applies.
#[must_use]
pub fn is_same_repo(pull: &Pull, repo: &str) -> bool {
    let same = |side: &Option<String>| {
        side.as_deref()
            .is_some_and(|r| r.eq_ignore_ascii_case(repo))
    };
    same(&pull.head_repo) && same(&pull.base_repo)
}

/// The page of a pull request, built from validated parts; no URL of Multica or GitHub is used.
#[must_use]
pub fn pull_url(repo: &str, number: u64) -> String {
    format!("https://github.com/{repo}/pull/{number}")
}
