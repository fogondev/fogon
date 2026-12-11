//! A problem report: its kind, how it is cleaned before it is kept and how two reports count as
//! the same one.

use crate::shared::domain::{multi_line, one_line, scrub};

/// What the tool answers, every time, whatever was reported and whatever happened to it: the agent
/// learns nothing from the answer and has nothing to wait for.
pub const ACK: &str = "Report recorded. Nobody will answer during this run: carry on with what you can do, and say in your final message what is blocked.";

/// The most characters of a summary.
pub const MAX_SUMMARY: usize = 200;
/// The most characters of the details.
pub const MAX_DETAILS: usize = 1_000;

/// What is broken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A credential, token or login that is missing, expired or rejected.
    Credential,
    /// A file or directory the task needs is not there.
    MissingFile,
    /// A tool that fails, or fails in silence: it returns nothing, or something wrong.
    ToolFailure,
    /// The machine or the sandbox is not what the task needs (a network, a toolchain, a service).
    Environment,
    /// The task cannot be done as written: it contradicts itself or lacks what it needs.
    TaskUnclear,
    /// None of the above.
    Other,
}

impl Kind {
    /// Every kind, in the order the tool lists them.
    pub const ALL: [Self; 6] = [
        Self::Credential,
        Self::MissingFile,
        Self::ToolFailure,
        Self::Environment,
        Self::TaskUnclear,
        Self::Other,
    ];

    /// The word the tool, the API and the store use.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Credential => "credential",
            Self::MissingFile => "missing_file",
            Self::ToolFailure => "tool_failure",
            Self::Environment => "environment",
            Self::TaskUnclear => "task_unclear",
            Self::Other => "other",
        }
    }

    /// Reads [`Kind::id`] back.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.id() == id)
    }
}

/// Where a problem stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    /// Nobody has dealt with it.
    Open,
    /// A person marked it as dealt with. A later report of the same thing opens a new problem.
    Resolved,
}

impl Status {
    /// The word the API and the store use.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
        }
    }

    /// Reads [`Status::id`] back.
    #[must_use]
    pub fn parse(id: &str) -> Option<Self> {
        match id {
            "open" => Some(Self::Open),
            "resolved" => Some(Self::Resolved),
            _ => None,
        }
    }
}

/// Why a report is not kept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Invalid {
    /// The kind is not one of [`Kind::ALL`].
    #[error("kind must be one of: {}", kind_list())]
    Kind,
    /// The summary is empty.
    #[error("summary must say in one line what is broken")]
    Summary,
}

fn kind_list() -> String {
    Kind::ALL.map(Kind::id).join(", ")
}

/// A report as the agent wrote it, cleaned: what the store keeps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewProblem {
    /// The project of the agent (the host's decision, never the agent's).
    pub project: String,
    /// What is broken.
    pub kind: Kind,
    /// One line, with anything that looks like a secret redacted.
    pub summary: String,
    /// The same text as [`normalize`] makes of it: two reports with the same project, kind and
    /// key are one problem.
    pub key: String,
    /// More words, redacted and cut.
    pub details: Option<String>,
    /// The run, when the host knows it.
    pub run: Option<String>,
    /// When it was reported, Unix milliseconds.
    pub at: i64,
}

impl NewProblem {
    /// Cleans what the agent sent. The text is untrusted: secrets are redacted (the tool tells the
    /// agent not to send any, which is a request and not a guarantee), control characters are
    /// escaped and long text is cut.
    ///
    /// # Errors
    /// [`Invalid`] when the kind is unknown or the summary is empty.
    #[allow(clippy::too_many_arguments)] // one cleaned field each; a params struct would only move them
    pub fn clean(
        project: &str,
        kind: &str,
        summary: &str,
        details: Option<&str>,
        run: Option<&str>,
        at: i64,
    ) -> Result<Self, Invalid> {
        let kind = Kind::parse(kind.trim()).ok_or(Invalid::Kind)?;
        let summary = one_line(&scrub(summary), MAX_SUMMARY).trim().to_owned();
        if summary.is_empty() {
            return Err(Invalid::Summary);
        }
        let details = details
            .map(|text| multi_line(&scrub(text), MAX_DETAILS).trim().to_owned())
            .filter(|text| !text.is_empty());
        Ok(Self {
            project: project.to_owned(),
            kind,
            key: normalize(&summary),
            summary,
            details,
            run: run.map(str::to_owned),
            at,
        })
    }
}

/// The text two summaries are compared by: lowercase, words separated by one space, no
/// punctuation at the ends. "Token expired." and "token  EXPIRED" are the same problem.
#[must_use]
pub fn normalize(summary: &str) -> String {
    let lower = summary.to_lowercase();
    let words: Vec<&str> = lower.split_whitespace().collect();
    words
        .join(" ")
        .trim_matches(|c: char| c.is_ascii_punctuation())
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clean(kind: &str, summary: &str, details: Option<&str>) -> Result<NewProblem, Invalid> {
        NewProblem::clean("shop", kind, summary, details, Some("run-1"), 10)
    }

    #[test]
    fn a_kind_round_trips_and_an_unknown_one_is_refused() {
        for kind in Kind::ALL {
            assert_eq!(Kind::parse(kind.id()), Some(kind));
        }
        assert_eq!(Kind::parse("secret"), None);
        let error = clean("secret", "x", None).unwrap_err();
        assert!(
            error
                .to_string()
                .contains("credential, missing_file, tool_failure")
        );
    }

    #[test]
    fn a_status_round_trips() {
        for status in [Status::Open, Status::Resolved] {
            assert_eq!(Status::parse(status.id()), Some(status));
        }
        assert_eq!(Status::parse("closed"), None);
    }

    #[test]
    fn summaries_that_differ_in_case_spacing_or_final_punctuation_share_a_key() {
        let a = clean("credential", "GitHub token expired.", None).unwrap();
        let b = clean("credential", "  github   TOKEN expired ", None).unwrap();
        assert_eq!(a.key, "github token expired");
        assert_eq!(a.key, b.key);
        let c = clean("credential", "github token revoked", None).unwrap();
        assert_ne!(a.key, c.key);
    }

    #[test]
    fn an_empty_summary_is_refused_and_a_long_or_multiline_one_is_cut_to_a_line() {
        assert_eq!(clean("other", "   ", None), Err(Invalid::Summary));
        let long = "x ".repeat(500);
        let p = clean("other", &long, None).unwrap();
        assert!(p.summary.chars().count() <= MAX_SUMMARY);
        let p = clean("other", "first\nsecond", None).unwrap();
        assert!(!p.summary.contains('\n'));
    }

    #[test]
    fn secrets_are_redacted_from_the_summary_and_the_details() {
        let p = clean(
            "credential",
            &format!(
                "push failed with {}{}",
                "ghp", "_abcdefghijklmnopqrstuvwxyz0123456789"
            ),
            Some(&format!(
                "header: Bearer {}{}\n-----BEGIN {} KEY-----\nabc\n-----END {} KEY-----",
                "sk-", "ant-api03-secretsecretsecretsecret", "PRIVATE", "PRIVATE"
            )),
        )
        .unwrap();
        let all = format!("{} {}", p.summary, p.details.as_deref().unwrap());
        assert!(!all.contains("ghp_") && !all.contains("sk-ant") && !all.contains("PRIVATE KEY"));
        assert!(all.contains("[redacted]"));
    }

    #[test]
    fn details_are_optional_cut_and_keep_their_lines() {
        assert_eq!(clean("other", "x", Some("  ")).unwrap().details, None);
        let p = clean("other", "x", Some("a\nb")).unwrap();
        assert_eq!(p.details.as_deref(), Some("a\nb"));
        let long = "y".repeat(5_000);
        let p = clean("other", "x", Some(&long)).unwrap();
        assert!(p.details.unwrap().chars().count() <= MAX_DETAILS);
    }

    #[test]
    fn the_acknowledgment_says_it_was_recorded_and_that_nobody_will_answer() {
        assert!(ACK.contains("recorded") && ACK.contains("Nobody will answer"));
    }
}
