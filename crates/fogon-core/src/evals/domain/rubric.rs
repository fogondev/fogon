//! The versioned rubric for the agent's prose: deterministic checks and model-graded criteria.

use serde::{Deserialize, Serialize};

use super::{CommentEffect, Effects};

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
    /// The body is mostly in `language` (share of function words).
    Language {
        /// The expected language.
        language: Language,
        /// The least share of the target language's function words, from 0 to 1.
        min_ratio: f64,
    },
    /// No absolute local path and no `file://` link.
    NoLocalPaths,
    /// At most `max` words.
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
            "no_local_paths" | "one_final_comment" => &[],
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
    /// What it does.
    pub kind: CriterionKind,
}

impl Criterion {
    /// Builds a `judge` criterion, validating its texts.
    ///
    /// # Errors
    /// A one-line reason when a text is missing, empty, over 500 characters or holds a hidden
    /// character.
    pub fn judge(id: String, question: String, pass_when: Option<String>) -> Result<Self, String> {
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

/// Applies the rubric to every comment the run posted.
#[must_use]
pub fn evaluate(rubric: &Rubric, effects: &Effects) -> Vec<RubricFailure> {
    let mut failures = Vec::new();
    for criterion in &rubric.criteria {
        let CriterionKind::Check(check) = &criterion.kind else {
            continue;
        };
        for (index, comment) in effects.comments.iter().enumerate() {
            if let Err(reason) = run(check, comment, effects) {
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

fn run(check: &Check, comment: &CommentEffect, effects: &Effects) -> Result<(), String> {
    match check {
        Check::Language {
            language,
            min_ratio,
        } => language_check(&comment.body, *language, *min_ratio),
        Check::NoLocalPaths => no_local_paths(&comment.body),
        Check::MaxWords { max } => {
            let words = comment.body.split_whitespace().count();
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

/// Share of the target language's function words among those of both languages, with code left
/// out. A body with fewer than 10 such words passes.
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
