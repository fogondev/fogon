//! `since_checks` of a pull request: what changed after the commit the gates approved.

use fogon_core::metrics::domain::IssueTitle;
use fogon_core::workflow::application::ForgeError;
use fogon_core::workflow::domain::ci_gate::Comparison;
use serde_json::{Value, json};

/// The most file names listed.
const MAX_FILES: usize = 50;
/// GitHub lists at most this many files of a comparison; a list this long may be cut.
const GITHUB_FILE_LIMIT: usize = 300;

/// How the pull request's head relates to the commit the gates approved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {
    /// Only commits were added after it.
    Ahead,
    /// The history was rewritten (GitHub's `diverged` or `behind`).
    Diverged,
    /// The comparison failed, or the commit is not in this repository.
    Unknown,
}

impl Relation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Ahead => "ahead",
            Self::Diverged => "diverged",
            Self::Unknown => "unknown",
        }
    }
}

/// The `since_checks` of one pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Since {
    head: String,
    relation: Relation,
    files: Vec<String>,
    truncated: bool,
}

impl Since {
    /// What the comparison of `head` (the checked commit) with the pull request's head says.
    pub(super) fn of(head: &str, read: Result<Option<Comparison>, ForgeError>) -> Self {
        let unknown = Self {
            head: head.to_owned(),
            relation: Relation::Unknown,
            files: Vec::new(),
            truncated: false,
        };
        let Ok(Some(comparison)) = read else {
            return unknown;
        };
        let relation = match comparison.status.as_str() {
            "ahead" => Relation::Ahead,
            "diverged" | "behind" => Relation::Diverged,
            _ => return unknown,
        };
        let (files, truncated) = match comparison.files {
            Some(files) => {
                let mut names: Vec<String> = files
                    .iter()
                    .map(|file| IssueTitle::new(&file.filename).as_str().to_owned())
                    .collect();
                names.sort();
                names.dedup();
                let cut = files.len() > MAX_FILES || files.len() >= GITHUB_FILE_LIMIT;
                names.truncate(MAX_FILES);
                (names, cut)
            }
            // GitHub gave no list: the files exist but are not known.
            None => (Vec::new(), true),
        };
        Self {
            head: head.to_owned(),
            relation,
            files,
            truncated,
        }
    }

    pub(super) fn json(&self) -> Value {
        json!({
            "head": self.head,
            "status": self.relation.as_str(),
            "files": self.files,
            "files_truncated": self.truncated,
        })
    }
}

#[cfg(test)]
mod tests {
    use fogon_core::workflow::domain::ci_gate::ChangedFile;

    use super::*;

    fn file(name: &str) -> ChangedFile {
        ChangedFile {
            filename: name.to_owned(),
            previous_filename: None,
        }
    }

    #[allow(clippy::unnecessary_wraps)] // the shape of the read it stands for
    fn compared(status: &str, names: &[&str]) -> Result<Option<Comparison>, ForgeError> {
        Ok(Some(Comparison {
            status: status.to_owned(),
            files: Some(names.iter().map(|name| file(name)).collect()),
        }))
    }

    #[test]
    fn ahead_lists_the_sorted_files() {
        let since = Since::of("44acd3e", compared("ahead", &["b.rs", "a.rs"])).json();
        assert_eq!(since["status"], "ahead");
        assert_eq!(since["head"], "44acd3e");
        assert_eq!(since["files"], json!(["a.rs", "b.rs"]));
        assert_eq!(since["files_truncated"], false);
    }

    #[test]
    fn diverged_and_behind_are_a_rewritten_history() {
        for status in ["diverged", "behind"] {
            let since = Since::of("44acd3e", compared(status, &["a.rs"])).json();
            assert_eq!(since["status"], "diverged");
        }
    }

    #[test]
    fn a_failed_or_missing_comparison_is_unknown_without_files() {
        for read in [Err(ForgeError), Ok(None), compared("identical", &["a.rs"])] {
            let since = Since::of("44acd3e", read).json();
            assert_eq!(since["status"], "unknown");
            assert_eq!(since["files"], json!([]));
            assert_eq!(since["files_truncated"], false);
        }
    }

    #[test]
    fn more_than_50_files_or_a_full_github_list_is_truncated() {
        let many: Vec<String> = (0..51).map(|n| format!("f{n:02}")).collect();
        let names: Vec<&str> = many.iter().map(String::as_str).collect();
        let since = Since::of("44acd3e", compared("ahead", &names)).json();
        assert_eq!(since["files"].as_array().unwrap().len(), 50);
        assert_eq!(since["files_truncated"], true);
        let full: Vec<String> = (0..300).map(|n| format!("f{n:03}")).collect();
        let names: Vec<&str> = full.iter().map(String::as_str).collect();
        let since = Since::of("44acd3e", compared("ahead", &names)).json();
        assert_eq!(since["files_truncated"], true);
        let none = Since::of(
            "44acd3e",
            Ok(Some(Comparison {
                status: "ahead".to_owned(),
                files: None,
            })),
        )
        .json();
        assert_eq!(none["files"], json!([]));
        assert_eq!(none["files_truncated"], true);
    }

    #[test]
    fn file_names_are_escaped_like_other_untrusted_text() {
        let since = Since::of("44acd3e", compared("ahead", &["a\u{202e}b"])).json();
        assert_eq!(since["files"], json!(["a<U+202E>b"]));
    }
}
