//! The size of a pull request for the `pr` guardrails (S8, T4.3): `pulls/{n}` for the totals and
//! `pulls/{n}/files` for the paths, the same `gh api` reads as the rest of the adapter.

use async_trait::async_trait;
use fogon_core::work::application::{PullStats, PullStatsError};
use fogon_core::work::domain::PullChange;
use serde::Deserialize;

use super::{GhForge, MAX_ID, split_repo};

/// Pages of files read (100 each): GitHub lists at most 3,000 files of a pull request.
const FILE_PAGES: u32 = 30;

#[derive(Deserialize)]
struct Totals {
    additions: u64,
    deletions: u64,
    changed_files: u64,
}

#[derive(Deserialize)]
struct FileRow {
    filename: String,
    previous_filename: Option<String>,
}

fn unreadable() -> PullStatsError {
    PullStatsError("GitHub could not be read".to_owned())
}

/// `(owner/repo, number)` of `https://github.com/owner/repo/pull/7`; nothing else is read.
fn parse(url: &str) -> Result<(String, u64), PullStatsError> {
    let bad = || PullStatsError("only github.com pull request URLs can be checked".to_owned());
    let rest = url.strip_prefix("https://github.com/").ok_or_else(bad)?;
    let mut parts = rest.trim_end_matches('/').split('/');
    let (Some(owner), Some(repo), Some("pull"), Some(number), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return Err(bad());
    };
    let number: u64 = number.parse().map_err(|_| bad())?;
    let repo = format!("{owner}/{repo}");
    split_repo(&repo).map_err(|_| bad())?;
    if !(1..MAX_ID).contains(&number) {
        return Err(bad());
    }
    Ok((repo, number))
}

#[async_trait]
impl PullStats for GhForge {
    async fn change_of(&self, url: &str) -> Result<PullChange, PullStatsError> {
        let (repo, number) = parse(url)?;
        let (owner, name) = split_repo(&repo).map_err(|_| unreadable())?;
        let base = format!("repos/{owner}/{name}/pulls/{number}");
        let totals: Totals = self
            .read(&base)
            .map_err(|_| unreadable())?
            .ok_or_else(|| PullStatsError("the pull request does not exist".to_owned()))?;
        let mut files = Vec::new();
        // Rows, not paths: a rename adds two paths and must not make a cut list look whole.
        let mut rows_seen: u64 = 0;
        for page in 1..=FILE_PAGES {
            let rows: Vec<FileRow> = self
                .read(&format!("{base}/files?per_page=100&page={page}"))
                .map_err(|_| unreadable())?
                .ok_or_else(unreadable)?;
            let last = rows.len() < 100;
            for row in rows {
                rows_seen += 1;
                files.extend(row.previous_filename);
                files.push(row.filename);
            }
            if last {
                break;
            }
        }
        // A list shorter than the count (GitHub cuts it at 3,000) cannot prove a path rule: refuse.
        if rows_seen < totals.changed_files {
            return Err(PullStatsError(
                "the pull request changes too many files to be listed".to_owned(),
            ));
        }
        Ok(PullChange {
            additions: totals.additions,
            deletions: totals.deletions,
            files,
        })
    }
}
