//! Whether the pull request moved after the gates approved it.

use super::Check;

/// The commit the gates approved that the pull request's head is not at: the head of the newest
/// check (by `at`) that names one. `None` when no check names a head, or when `pr_head` starts with
/// it (heads are 7 to 40 hex characters), so the pull request is at the checked commit.
#[must_use]
pub fn checked_head<'a>(checks: &'a [Check], pr_head: &str) -> Option<&'a str> {
    let head = checks
        .iter()
        .filter(|check| check.head.is_some())
        .max_by_key(|check| check.at)?
        .head
        .as_deref()?;
    (!pr_head.starts_with(head)).then_some(head)
}
