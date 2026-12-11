//! The reviews-only rule (D84, ADR 0020): a later head stands for the approved one when every
//! change since only touches `.fogon/reviews/`. Pure: the comparison is read by the adapter.

/// The only directory a later commit may change.
pub const REVIEWS_PREFIX: &str = ".fogon/reviews/";

/// GitHub lists at most this many files of a comparison; a list this long may be cut.
const FILE_CAP: usize = 300;

/// One file changed between two commits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedFile {
    /// Its path now.
    pub filename: String,
    /// Its path before a rename.
    pub previous_filename: Option<String>,
}

/// GitHub's comparison of two commits, as far as the rule reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comparison {
    /// `ahead`, `behind`, `identical` or `diverged`.
    pub status: String,
    /// The changed files; `None` when GitHub gave no list.
    pub files: Option<Vec<ChangedFile>>,
}

/// Whether the compared head stands for the base: it is a later commit and only
/// `.fogon/reviews/` changed. Anything unclear is `false`.
#[must_use]
pub fn reviews_only(comparison: &Comparison) -> bool {
    let Some(files) = comparison.files.as_deref() else {
        return false;
    };
    comparison.status == "ahead"
        && files.len() < FILE_CAP
        && files.iter().all(|file| {
            file.filename.starts_with(REVIEWS_PREFIX)
                && file
                    .previous_filename
                    .as_deref()
                    .is_none_or(|p| p.starts_with(REVIEWS_PREFIX))
        })
}
