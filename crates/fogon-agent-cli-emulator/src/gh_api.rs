//! `gh api --method GET <path>` for the paths of `.fogon/contracts/github.yaml` 1.3.0 (FOGO-143, FOGO-188).
//!
//! Answers come from `state.api`: entries by path. An entry becomes visible after that many earlier
//! calls of the same path, so a check can go from missing to pending to completed across polls.
//! Any other path is unsupported (exit 97); a path with no visible entry is a 404.

use std::time::Duration;

use serde_json::Value;

use crate::Fail;
use crate::state::State;

/// Whether `path` is one of the contract's read paths, with its exact query.
fn in_contract(path: &str) -> bool {
    let (bare, query) = path.split_once('?').unwrap_or((path, ""));
    let parts: Vec<&str> = bare.split('/').collect();
    let number = |text: &str| !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit());
    let name = |text: &str| !text.is_empty() && !text.contains(['?', '&', ' ']);
    match parts.as_slice() {
        ["repos", o, r, "pulls", n] => name(o) && name(r) && number(n) && query.is_empty(),
        ["repos", o, r, "pulls", n, "reviews"] => {
            let page = query.strip_prefix("per_page=100&page=").unwrap_or("");
            let page_ok = number(page) && page.parse::<u32>().is_ok_and(|p| (1..=10).contains(&p));
            name(o) && name(r) && number(n) && page_ok
        }
        ["repos", o, r, "rules", "branches", b] => {
            name(o) && name(r) && name(b) && query == "per_page=100"
        }
        ["repos", o, r, "commits", sha, "check-runs"] => {
            let page = query.strip_prefix("per_page=100&page=").unwrap_or("");
            let sha_ok =
                sha.len() == 40 && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
            let page_ok = number(page) && page.parse::<u32>().is_ok_and(|p| (1..=10).contains(&p));
            name(o) && name(r) && sha_ok && page_ok
        }
        ["repos", o, r, "check-runs", id, "annotations"] => {
            name(o) && name(r) && number(id) && query == "per_page=50"
        }
        ["repos", o, r, "actions", "jobs", id, "logs"] => {
            name(o) && name(r) && number(id) && query.is_empty()
        }
        ["repos", o, r, "compare", range] => {
            // The base may be a verdict's abbreviated commit (7 to 40 hex); the head is whole.
            let sha_ok = |sha: &str, least: usize| {
                (least..=40).contains(&sha.len())
                    && sha.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            };
            let both = range
                .split_once("...")
                .is_some_and(|(a, b)| sha_ok(a, 7) && b.len() == 40 && sha_ok(b, 40));
            name(o) && name(r) && both && query == "per_page=1"
        }
        _ => false,
    }
}

pub(crate) fn run(state: &State, path: &str) -> Result<String, Fail> {
    if !in_contract(path) {
        return Err(Fail::Unsupported(format!("gh api {path}")));
    }
    let earlier = state
        .calls
        .iter()
        .filter(|c| c.tool == "gh" && c.args == ["api", "--method", "GET", path])
        .count() as u64;
    let entry = state
        .api
        .iter()
        .filter(|e| e.path == path && e.visible_after_calls <= earlier)
        .max_by_key(|e| e.visible_after_calls);
    let Some(entry) = entry else {
        return Err(Fail::Bare("gh: Not Found (HTTP 404)".to_owned()));
    };
    if entry.delay_ms > 0 {
        std::thread::sleep(Duration::from_millis(entry.delay_ms));
    }
    if entry.status == 404 {
        return Err(Fail::Bare("gh: Not Found (HTTP 404)".to_owned()));
    }
    if entry.status >= 400 {
        return Err(Fail::Bare(format!("gh: HTTP {}", entry.status)));
    }
    if entry.oversize_bytes > 0 {
        return Ok("a".repeat(entry.oversize_bytes));
    }
    Ok(match &entry.body {
        Value::String(text) => text.clone(),
        other => format!("{other}\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::in_contract;

    #[test]
    fn only_the_contract_paths_with_their_queries_are_supported() {
        let sha = "0123456789abcdef0123456789abcdef01234567";
        for ok in [
            "repos/o/r/pulls/7".to_owned(),
            "repos/o/r/pulls/7/reviews?per_page=100&page=10".to_owned(),
            "repos/o/r/rules/branches/fogon%2Fx?per_page=100".to_owned(),
            format!("repos/o/r/commits/{sha}/check-runs?per_page=100&page=3"),
            "repos/o/r/check-runs/9/annotations?per_page=50".to_owned(),
            "repos/o/r/actions/jobs/9/logs".to_owned(),
            format!("repos/o/r/compare/{sha}...{sha}?per_page=1"),
            format!("repos/o/r/compare/0123456...{sha}?per_page=1"),
        ] {
            assert!(in_contract(&ok), "{ok}");
        }
        for bad in [
            "repos/o/r/pulls/x".to_owned(),
            "repos/o/r/pulls/7?x=1".to_owned(),
            "repos/o/r/pulls/7/reviews".to_owned(),
            "repos/o/r/pulls/7/reviews?per_page=100&page=11".to_owned(),
            "repos/o/r/pulls/7/reviews?per_page=30&page=1".to_owned(),
            "repos/o/r/rules/branches/b".to_owned(),
            format!("repos/o/r/commits/{sha}/status"),
            format!("repos/o/r/commits/{sha}/check-runs?per_page=100&page=11"),
            "repos/o/r/git/refs".to_owned(),
            format!("repos/o/r/compare/{sha}...{sha}"),
            "repos/o/r/compare/main...develop?per_page=1".to_owned(),
            format!("repos/o/r/compare/012345...{sha}?per_page=1"),
            "user".to_owned(),
        ] {
            assert!(!in_contract(&bad), "{bad}");
        }
    }
}
