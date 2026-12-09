//! The versioned rubric for the brigade's prose: criteria that are deterministic checks.

use crate::workflow::domain::ci_gate::{HeaderRead, read_message_header};
use serde::{Deserialize, Serialize};

use super::{CommentEffect, Effects, MessageHeader};

/// The kinds a header may name.
const KINDS: [&str; 4] = ["handoff", "question", "verdict", "note"];

/// The language a message is expected to be written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// Spanish.
    Spanish,
    /// English.
    English,
}

/// A built-in deterministic check; the closed list of rubric v1.
#[derive(Debug, Clone, PartialEq)]
pub enum Check {
    /// A valid header: fields, `transition` rules, question recipient, `task` equal to the issue.
    HeaderValid,
    /// A handoff's `transition` equals a status change the run made.
    TransitionMatches,
    /// Every artifact path exists on a branch the run changed.
    ArtifactsExist,
    /// The body is mostly in `language` (share of function words).
    Language {
        /// The expected language.
        language: Language,
        /// The least share of the target language's function words, from 0 to 1.
        min_ratio: f64,
    },
    /// No absolute local path and no `file://` link.
    NoLocalPaths,
    /// At most `max` words after the header.
    MaxWords {
        /// The most words.
        max: usize,
    },
    /// The turn posted exactly one top-level comment.
    OneFinalComment,
}

impl Check {
    /// Builds a check from its name and parameters.
    ///
    /// # Errors
    /// A one-line reason for an unknown name, an unknown or missing parameter, or a bad value.
    pub fn build(
        name: &str,
        language: Option<&str>,
        min_ratio: Option<f64>,
        max: Option<usize>,
    ) -> Result<Self, String> {
        let given = [
            ("language", language.is_some()),
            ("min_ratio", min_ratio.is_some()),
            ("max", max.is_some()),
        ];
        let allowed: &[&str] = match name {
            "header_valid" | "transition_matches" | "artifacts_exist" | "no_local_paths"
            | "one_final_comment" => &[],
            "language" => &["language", "min_ratio"],
            "max_words" => &["max"],
            _ => return Err(format!("unknown check {}", super::printable(name))),
        };
        if let Some((param, _)) = given
            .iter()
            .find(|(param, set)| *set && !allowed.contains(param))
        {
            return Err(format!("check {name} takes no param {param}"));
        }
        Ok(match name {
            "header_valid" => Self::HeaderValid,
            "transition_matches" => Self::TransitionMatches,
            "artifacts_exist" => Self::ArtifactsExist,
            "no_local_paths" => Self::NoLocalPaths,
            "one_final_comment" => Self::OneFinalComment,
            "max_words" => Self::MaxWords {
                max: max.ok_or("check max_words needs param max")?,
            },
            _ => {
                let language = match language.ok_or("check language needs param language")? {
                    "es" => Language::Spanish,
                    "en" => Language::English,
                    other => {
                        return Err(format!(
                            "language {} is not es or en",
                            super::printable(other)
                        ));
                    }
                };
                let min_ratio = min_ratio.ok_or("check language needs param min_ratio")?;
                if !(0.0..=1.0).contains(&min_ratio) {
                    return Err("min_ratio must be between 0 and 1".to_owned());
                }
                Self::Language {
                    language,
                    min_ratio,
                }
            }
        })
    }
}

/// Which messages a criterion looks at. A message with no header is looked at whatever `kinds`
/// says, because it could be any kind.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct AppliesTo {
    /// Header kinds.
    pub kinds: Option<Vec<String>>,
    /// Addressed to the human (`to` has `human`, or the Chief of Staff's question) or not.
    pub addressed_to_human: Option<bool>,
}

/// The graders a rubric may name, as (provider, model). A new model needs a human decision
/// (ADR 0011) and a rubric bump; no flag, variable or file changes this list.
pub const APPROVED_GRADER_MODELS: [(&str, &str); 1] = [("claude-code", "claude-sonnet-5-5")];

/// The longest `judge` or `pass_when` text.
const MAX_JUDGE_TEXT: usize = 500;

/// The model that grades the `judge` criteria.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Grader {
    /// The provider (`claude-code`).
    pub provider: String,
    /// The model id.
    pub model: String,
}

/// What a criterion does.
#[derive(Debug, Clone, PartialEq)]
pub enum CriterionKind {
    /// A deterministic check.
    Check(Check),
    /// A question for the grader model, with the anchor of a pass.
    Judge {
        /// The question.
        question: String,
        /// What a passing message looks like.
        pass_when: String,
    },
}

/// One rule of the rubric.
#[derive(Debug, Clone, PartialEq)]
pub struct Criterion {
    /// Name used in grades.
    pub id: String,
    /// The messages it looks at.
    pub applies_to: AppliesTo,
    /// What it does.
    pub kind: CriterionKind,
}

impl Criterion {
    /// Builds a `judge` criterion, validating its texts.
    ///
    /// # Errors
    /// A one-line reason when a text is missing, empty, over 500 characters or holds a hidden
    /// character.
    pub fn judge(
        id: String,
        applies_to: AppliesTo,
        question: String,
        pass_when: Option<String>,
    ) -> Result<Self, String> {
        let pass_when = pass_when.ok_or("a judge criterion needs pass_when")?;
        for (name, text) in [("judge", &question), ("pass_when", &pass_when)] {
            if text.trim().is_empty() {
                return Err(format!("{name} is empty"));
            }
            if text.chars().count() > MAX_JUDGE_TEXT {
                return Err(format!("{name} is over {MAX_JUDGE_TEXT} characters"));
            }
            if text.chars().any(super::is_hidden) {
                return Err(format!("{name} holds a control or format character"));
            }
        }
        Ok(Self {
            id,
            applies_to,
            kind: CriterionKind::Judge {
                question,
                pass_when,
            },
        })
    }
}

/// The versioned rubric.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Rubric {
    /// Bumped whenever a criterion changes meaning.
    pub version: u32,
    /// One line per version.
    pub changelog: Vec<String>,
    /// The model that grades `judge` criteria; required exactly when there are some.
    pub grader: Option<Grader>,
    /// The criteria.
    pub criteria: Vec<Criterion>,
}

impl Rubric {
    /// The `judge` criteria.
    pub fn judge_criteria(&self) -> impl Iterator<Item = &Criterion> {
        self.criteria
            .iter()
            .filter(|c| matches!(c.kind, CriterionKind::Judge { .. }))
    }

    /// Checks the grader block against the criteria and the approved list.
    ///
    /// # Errors
    /// A one-line reason.
    pub fn validate_grader(&self) -> Result<(), String> {
        let judges = self.judge_criteria().count();
        match &self.grader {
            None if judges > 0 => Err("judge criteria need a grader block".to_owned()),
            Some(_) if judges == 0 => Err("a grader block needs a judge criterion".to_owned()),
            Some(grader)
                if !APPROVED_GRADER_MODELS
                    .contains(&(grader.provider.as_str(), grader.model.as_str())) =>
            {
                Err("grader model needs a human decision (ADR 0011)".to_owned())
            }
            _ => Ok(()),
        }
    }
}

/// A criterion a message did not meet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RubricFailure {
    /// The criterion id.
    pub criterion: String,
    /// Position of the message among the comments of the turn, from 0.
    pub message: usize,
    /// Why.
    pub reason: String,
}

struct Message<'a> {
    comment: &'a CommentEffect,
    header: Option<MessageHeader>,
    text: &'a str,
}

/// Applies the rubric to every comment the run posted.
#[must_use]
pub fn evaluate(rubric: &Rubric, issue_key: &str, effects: &Effects) -> Vec<RubricFailure> {
    let messages: Vec<Message<'_>> = effects
        .comments
        .iter()
        .map(|comment| {
            let (header, text) = MessageHeader::split(&comment.body);
            Message {
                comment,
                header,
                text,
            }
        })
        .collect();
    let mut failures = Vec::new();
    for criterion in &rubric.criteria {
        for (index, message) in messages.iter().enumerate() {
            let CriterionKind::Check(check) = &criterion.kind else {
                continue;
            };
            if !applies(&criterion.applies_to, message) {
                continue;
            }
            if let Err(reason) = run(check, message, issue_key, effects) {
                failures.push(RubricFailure {
                    criterion: criterion.id.clone(),
                    message: index,
                    reason,
                });
            }
        }
    }
    failures
}

/// Whether a criterion looks at the comment at `index` of `effects`.
#[must_use]
pub fn criterion_applies(criterion: &Criterion, effects: &Effects, index: usize) -> bool {
    effects.comments.get(index).is_some_and(|comment| {
        let (header, text) = MessageHeader::split(&comment.body);
        applies(
            &criterion.applies_to,
            &Message {
                comment,
                header,
                text,
            },
        )
    })
}

fn applies(to: &AppliesTo, message: &Message<'_>) -> bool {
    let kind = message.header.as_ref().map(|h| h.kind.as_str());
    if let (Some(kinds), Some(kind)) = (&to.kinds, kind)
        && !kinds.iter().any(|k| k == kind)
    {
        return false;
    }
    to.addressed_to_human.is_none_or(|want| {
        let human = message
            .header
            .as_ref()
            .is_some_and(|h| h.to.iter().any(|t| t == "human"))
            || (message.comment.author == "chief-of-staff" && kind == Some("question"));
        human == want
    })
}

fn run(check: &Check, message: &Message<'_>, key: &str, effects: &Effects) -> Result<(), String> {
    match check {
        Check::HeaderValid => header_valid(message, key),
        Check::TransitionMatches => transition_matches(message, effects),
        Check::ArtifactsExist => artifacts_exist(message, effects),
        Check::Language {
            language,
            min_ratio,
        } => language_check(message.text, *language, *min_ratio),
        Check::NoLocalPaths => no_local_paths(&message.comment.body),
        Check::MaxWords { max } => {
            let words = message.text.split_whitespace().count();
            if words > *max {
                return Err(format!("{words} words, at most {max}"));
            }
            Ok(())
        }
        Check::OneFinalComment => {
            let top = effects
                .comments
                .iter()
                .filter(|c| c.parent.is_none())
                .count();
            if top != 1 {
                return Err(format!("{top} top-level comments, expected 1"));
            }
            Ok(())
        }
    }
}

fn header_valid(message: &Message<'_>, key: &str) -> Result<(), String> {
    let header = message.header.as_ref().ok_or("no header")?;
    // The guard counts a message only when it reads its header (FOGO-190); the grader's own reader
    // also takes a bare header, so the guard's reader decides here.
    if !matches!(
        read_message_header(&message.comment.body),
        HeaderRead::Valid(_)
    ) {
        return Err("the header is not a fenced ```yaml block the guard reads".to_owned());
    }
    if !KINDS.contains(&header.kind.as_str()) {
        return Err(format!("unknown kind {}", super::printable(&header.kind)));
    }
    for (name, empty) in [
        ("from", header.from.is_empty()),
        ("to", header.to.is_empty()),
        ("task", header.task.is_empty()),
    ] {
        if empty {
            return Err(format!("header lacks {name}"));
        }
    }
    if header.task != key {
        return Err(format!(
            "task {} is not the issue {key}",
            super::printable(&header.task)
        ));
    }
    match (header.kind.as_str(), &header.transition) {
        ("handoff", None) => return Err("a handoff needs a transition".to_owned()),
        ("question" | "note", Some(_)) => {
            return Err(format!("a {} has no transition", header.kind));
        }
        _ => {}
    }
    if header.kind == "question"
        && message.comment.author != "chief-of-staff"
        && !header.to.iter().any(|t| t == "chief-of-staff")
    {
        return Err("a question goes to chief-of-staff".to_owned());
    }
    Ok(())
}

fn transition_matches(message: &Message<'_>, effects: &Effects) -> Result<(), String> {
    let Some(header) = message.header.as_ref().filter(|h| h.kind == "handoff") else {
        return Ok(());
    };
    let said = header
        .transition
        .as_deref()
        .ok_or("handoff has no transition")?;
    let made = effects
        .status_changes
        .iter()
        .any(|m| format!("{} -> {}", m.from, m.to) == said);
    if made {
        Ok(())
    } else {
        Err(format!(
            "transition {} was not made by the run",
            super::printable(said)
        ))
    }
}

fn artifacts_exist(message: &Message<'_>, effects: &Effects) -> Result<(), String> {
    let Some(header) = &message.header else {
        return Ok(());
    };
    let missing: Vec<String> = header
        .artifacts
        .iter()
        .filter(|a| !a.contains("://"))
        .filter(|a| !effects.branches.values().any(|b| b.changed.contains(a)))
        .map(|a| super::printable(a))
        .collect();
    if missing.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "artifacts not on a pushed branch: {}",
            missing.join(", ")
        ))
    }
}

fn no_local_paths(body: &str) -> Result<(), String> {
    const MARKERS: [&str; 6] = ["/Users/", "/home/", "/tmp/", "/private/", "C:\\", "file://"];
    match MARKERS.iter().find(|m| body.contains(*m)) {
        Some(found) => Err(format!("contains {found}")),
        None => Ok(()),
    }
}

const SPANISH: &[&str] = &[
    "el", "la", "los", "las", "un", "una", "unos", "unas", "de", "del", "y", "o", "que", "en",
    "con", "por", "para", "es", "son", "está", "están", "se", "su", "sus", "al", "lo", "como",
    "pero", "más", "muy", "ya", "si", "este", "esta", "estos", "estas", "fue", "ser", "hay",
    "tiene", "puede", "sin", "sobre", "entre", "cuando", "también", "gracias", "quedó",
];

const ENGLISH: &[&str] = &[
    "the", "an", "and", "of", "to", "in", "is", "are", "was", "were", "be", "been", "it", "its",
    "this", "that", "these", "those", "for", "with", "on", "at", "by", "from", "as", "not", "but",
    "have", "has", "had", "will", "can", "you", "we", "they", "he", "she", "if", "then", "so",
    "which", "who", "when", "also", "there", "should", "would",
];

/// Share of the target language's function words among those of both languages, with code and
/// the header left out. A body with fewer than 10 such words passes.
fn language_check(text: &str, language: Language, min_ratio: f64) -> Result<(), String> {
    let mut spanish = 0u32;
    let mut english = 0u32;
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let mut in_code = false;
        for piece in line.split('`') {
            if !in_code {
                for word in piece.split(|c: char| !c.is_alphabetic()) {
                    let word = word.to_lowercase();
                    spanish += u32::from(SPANISH.contains(&word.as_str()));
                    english += u32::from(ENGLISH.contains(&word.as_str()));
                }
            }
            in_code = !in_code;
        }
    }
    let total = spanish + english;
    if total < 10 {
        return Ok(());
    }
    let target = match language {
        Language::Spanish => spanish,
        Language::English => english,
    };
    let ratio = f64::from(target) / f64::from(total);
    if ratio >= min_ratio {
        Ok(())
    } else {
        Err(format!(
            "{target} of {total} function words are in the expected language ({ratio:.2}, at least {min_ratio})"
        ))
    }
}
