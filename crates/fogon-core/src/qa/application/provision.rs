//! The runner's own clone of the code it builds (behavior 11).

use super::exec_ports::{CloneState, Source, SourceClone};
use crate::qa::domain::{Refusal, buildable_under_fogon};

/// A clone checked at its commit, with its state just before the build.
pub(super) struct Provisioned {
    pub clone: Box<dyn SourceClone>,
    pub before: CloneState,
}

/// Fetches the tip of `branch` as recorded now, clones that SHA, and proves that `commit` is on it,
/// that its `.fogon/` holds nothing Cargo or rustup would act on, and that the clone is clean at
/// `commit`. Every check uses the recorded SHA, never a ref.
pub(super) fn provision(
    source: &dyn Source,
    url: &str,
    branch: &str,
    flag: &str,
    commit: &str,
) -> Result<Provisioned, Refusal> {
    let fail = |what: &str, reason: String| Refusal::new(format!("{what} {url}: {reason}"));
    let tip = source
        .tip(url, branch)
        .map_err(|r| fail(&format!("cannot read {branch} of"), r))?;
    let clone = source
        .fetch(url, &tip)
        .map_err(|r| fail("cannot fetch", r))?;
    let on_branch = clone
        .contains(commit, &tip)
        .map_err(|r| fail("cannot check", r))?;
    if !on_branch {
        return Err(Refusal::new(format!(
            "{flag} {commit} is not on {branch} of {url}"
        )));
    }
    let files = clone
        .fogon_files(commit)
        .map_err(|r| fail("cannot list", r))?;
    if let Some(path) = buildable_under_fogon(&files) {
        return Err(Refusal::new(format!(
            "{flag} {commit}: {path} under .fogon/ would be built by Cargo"
        )));
    }
    clone
        .checkout(commit)
        .map_err(|r| fail("cannot check out", r))?;
    let before = clone.state(commit).map_err(|r| fail("cannot inspect", r))?;
    if before.head != commit || !before.status.is_empty() {
        return Err(Refusal::new(format!(
            "{flag} {commit}: the clone is not clean at the commit"
        )));
    }
    Ok(Provisioned { clone, before })
}

/// Whether the clone is as it was before the build: `HEAD` and the commit's tree the same, and
/// nothing but `target/` in `git status`.
pub(super) fn unchanged(before: &CloneState, after: &CloneState) -> bool {
    after.head == before.head
        && after.tree == before.tree
        && after
            .status
            .iter()
            .all(|path| path == "target" || path.starts_with("target/"))
}
