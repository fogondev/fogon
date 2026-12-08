//! Change detection behind `pass.changed` (FOGO-94 Decision 9, step 3).

use std::collections::HashMap;

/// What the pass shows of one pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrFacts {
    /// `owner/name`.
    pub repo: String,
    /// The pull request number.
    pub number: u64,
    /// `open`, `closed` or `merged`.
    pub state: &'static str,
    /// The head commit.
    pub head_sha: String,
    /// `none`, `pending`, `failing` or `passing`.
    pub ci: &'static str,
    /// `approved`, `changes_requested` or none.
    pub review_decision: Option<&'static str>,
}

/// The facts of each issue at its last refresh.
#[derive(Debug, Default)]
pub struct PassTracker {
    seen: HashMap<String, Vec<PrFacts>>,
}

impl PassTracker {
    /// Records the facts of `issue` (sorted here, so the order they come in does not matter) and
    /// says whether they differ from the previous refresh. The first refresh of an issue is not a
    /// change.
    pub fn observe(&mut self, issue: &str, mut facts: Vec<PrFacts>) -> bool {
        facts.sort_by(|a, b| (&a.repo, a.number).cmp(&(&b.repo, b.number)));
        self.seen
            .insert(issue.to_owned(), facts.clone())
            .is_some_and(|before| before != facts)
    }

    /// Forgets every issue not in `keep` (one that left `ready_for_human`).
    pub fn retain<'a>(&mut self, keep: impl IntoIterator<Item = &'a str>) {
        let keep: std::collections::HashSet<&str> = keep.into_iter().collect();
        self.seen.retain(|key, _| keep.contains(key.as_str()));
    }

    /// Whether the issue has facts from an earlier refresh.
    #[must_use]
    pub fn knows(&self, issue: &str) -> bool {
        self.seen.contains_key(issue)
    }
}
