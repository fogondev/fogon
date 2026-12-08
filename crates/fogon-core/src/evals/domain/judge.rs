//! Model-graded prose: judgments, the grader's prompt and its strict answer (FOGO-65, F5–F7).

use serde::{Deserialize, Serialize};

use super::{UsageEntry, is_hidden, printable};

/// The version of `evals/harness/grader.md`; bump it with the template.
pub const GRADER_PROMPT_VERSION: u32 = 1;
/// The longest message the grader is sent, in characters.
pub const MAX_MESSAGE_CHARS: usize = 32_768;
/// The longest stored reason, in characters.
pub const MAX_REASON_CHARS: usize = 300;
/// Tokens a grader call is estimated to need before its criteria.
pub const CALL_BASE_TOKENS: u64 = 4_000;
/// Tokens each criterion of a call adds to the estimate.
pub const CALL_CRITERION_TOKENS: u64 = 300;

/// What the grader said about one criterion of one message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    /// The criterion is met.
    Pass,
    /// It is not.
    Fail,
    /// No usable answer: never counted in a pass rate.
    Ungraded,
}

/// Who graded, with enough to compare like with like.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct JudgmentGrader {
    /// The provider.
    pub provider: String,
    /// The model id.
    pub model: String,
    /// The provider CLI version of the image.
    pub cli_version: String,
    /// The image's content id.
    pub image: String,
}

/// One stored judgment.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Judgment {
    /// The comment's position among the turn's comments, from 0.
    pub message: usize,
    /// The criterion id.
    pub criterion: String,
    /// The verdict.
    pub verdict: Verdict,
    /// Why, redacted, bounded and printable.
    pub reason: String,
    /// Who graded.
    pub grader: JudgmentGrader,
    /// The rubric version.
    pub rubric_version: u32,
    /// The prompt template version.
    pub grader_prompt_version: u32,
    /// The call this belongs to; its usage is repeated on each judgment of the call.
    pub call: u32,
    /// The tokens of the call.
    pub usage: Vec<UsageEntry>,
}

/// A criterion as the prompt shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Asked<'a> {
    /// The criterion id.
    pub id: &'a str,
    /// The question.
    pub question: &'a str,
    /// What a pass looks like.
    pub pass_when: &'a str,
}

/// Makes hidden characters visible, except newline and tab, as `\u{<hex>}`.
#[must_use]
pub fn visible(text: &str) -> String {
    use std::fmt::Write as _;

    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if is_hidden(c) && c != '\n' && c != '\t' {
            let _ = write!(out, "\\u{{{:x}}}", u32::from(c));
        } else {
            out.push(c);
        }
    }
    out
}

/// Renders the template in one pass, so text inserted for one placeholder is never scanned for
/// the others (CISO N1). `{criteria}`, `{nonce}` and `{message}` are replaced; the message is
/// made visible first.
#[must_use]
pub fn render_prompt(template: &str, asked: &[Asked<'_>], nonce: &str, message: &str) -> String {
    use std::fmt::Write as _;

    let mut criteria = String::new();
    for a in asked {
        let _ = writeln!(
            criteria,
            "- id: {}\n  question: {}\n  passes when: {}",
            a.id, a.question, a.pass_when
        );
    }
    let message = visible(message);
    let mut out = String::with_capacity(template.len() + message.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let value = [
            ("{criteria}", criteria.as_str()),
            ("{nonce}", nonce),
            ("{message}", message.as_str()),
        ]
        .into_iter()
        .find(|(name, _)| rest.starts_with(name));
        if let Some((name, value)) = value {
            out.push_str(value);
            rest = &rest[name.len()..];
        } else {
            out.push('{');
            rest = &rest[1..];
        }
    }
    out.push_str(rest);
    out
}

/// A stored reason: the token redacted, then cut, then made printable.
#[must_use]
pub fn clean_reason(secrets: &[String], text: &str) -> String {
    let mut text = text.to_owned();
    for secret in secrets.iter().filter(|s| !s.is_empty()) {
        text = text.replace(secret.as_str(), "[redacted]");
    }
    printable(&text.chars().take(MAX_REASON_CHARS).collect::<String>())
}

/// The estimate of one call: a base plus a share per criterion, saturating.
#[must_use]
pub fn call_estimate(criteria: usize) -> u64 {
    CALL_BASE_TOKENS.saturating_add(CALL_CRITERION_TOKENS.saturating_mul(criteria as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEMPLATE: &str =
        "C:\n{criteria}\nBEGIN MESSAGE {nonce}\n{message}\nEND MESSAGE {nonce}\n";

    fn asked() -> Vec<Asked<'static>> {
        vec![Asked {
            id: "a",
            question: "Q?",
            pass_when: "P.",
        }]
    }

    #[test]
    fn hidden_characters_are_shown_as_escapes_and_the_body_sits_between_the_nonce_lines() {
        let out = render_prompt(
            TEMPLATE,
            &asked(),
            "N1",
            "x\u{e0041}\u{202e}\u{200b}\x1b\ty\n",
        );
        for shown in ["\\u{e0041}", "\\u{202e}", "\\u{200b}", "\\u{1b}"] {
            assert!(out.contains(shown), "{out}");
        }
        assert!(!out.contains('\u{202e}') && !out.contains('\x1b'));
        assert!(out.contains("BEGIN MESSAGE N1\nx"));
        assert!(out.contains("\ty\n\nEND MESSAGE N1"));
        assert_eq!(out.matches("N1").count(), 2);
    }

    #[test]
    fn a_body_holding_placeholders_stays_literal() {
        let out = render_prompt(TEMPLATE, &asked(), "N1", "{nonce} {criteria} {message}");
        assert!(out.contains("\n{nonce} {criteria} {message}\n"));
        assert_eq!(out.matches("N1").count(), 2);
        assert_eq!(out.matches("- id: a").count(), 1);
    }

    #[test]
    fn a_reason_is_redacted_then_cut_then_printable() {
        let long = format!("tok-secret {}\u{202e}", "y".repeat(400));
        let clean = clean_reason(&["tok-secret".to_owned()], &long);
        assert!(clean.starts_with("[redacted] y"));
        assert_eq!(clean.chars().count(), MAX_REASON_CHARS);
        assert_eq!(clean_reason(&[], "a\u{202e}"), "a?");
    }

    #[test]
    fn the_estimate_adds_a_share_per_criterion() {
        assert_eq!(call_estimate(2), 4_600);
    }
}
