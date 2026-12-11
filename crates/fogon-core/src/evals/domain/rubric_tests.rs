//! Each built-in check with a passing and a failing message.

use std::collections::BTreeMap;

use super::*;
use crate::evals::domain::BranchEffect;

fn effects(comments: Vec<(&str, Option<&str>, &str)>) -> Effects {
    Effects {
        assignee: None,
        comments: comments
            .into_iter()
            .map(|(author, parent, body)| CommentEffect {
                author: author.into(),
                parent: parent.map(Into::into),
                body: body.into(),
            })
            .collect(),
        metadata: BTreeMap::new(),
        created_issues: vec![],
        problems: vec![],
        prs: vec![],
        branches: BTreeMap::from([(
            "fogon/EVAL-1".to_owned(),
            BranchEffect {
                commits: 1,
                changed: vec![".fogon/specs/EVAL-1.md".into()],
            },
        )]),
        unsupported_calls: vec![],
        collect_error: None,
    }
}

/// The failures a check found, as `<message>:<reason>`.
#[derive(Debug)]
struct Found(Vec<String>);

impl Found {
    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl std::ops::Deref for Found {
    type Target = Vec<String>;
    fn deref(&self) -> &Vec<String> {
        &self.0
    }
}

impl<const N: usize> PartialEq<[&str; N]> for Found {
    fn eq(&self, other: &[&str; N]) -> bool {
        self.0 == other.as_slice()
    }
}

impl<const N: usize> PartialEq<[String; N]> for Found {
    fn eq(&self, other: &[String; N]) -> bool {
        self.0 == other.as_slice()
    }
}

fn check(check: Check, comments: Vec<(&str, Option<&str>, &str)>) -> Found {
    let rubric = Rubric {
        version: 1,
        changelog: vec![],
        grader: None,
        criteria: vec![Criterion {
            id: "c".into(),
            kind: CriterionKind::Check(check),
        }],
    };
    Found(
        evaluate(&rubric, &effects(comments))
            .into_iter()
            .map(|f| format!("{}:{}", f.message, f.reason))
            .collect(),
    )
}

#[test]
fn local_paths_are_rejected() {
    assert!(check(Check::NoLocalPaths, vec![("a", None, "see src/lib.rs")]).is_empty());
    for bad in [
        "/Users/x/a",
        "in /home/x",
        "/tmp/a",
        "/private/a",
        "C:\\a",
        "file:///a",
    ] {
        assert_eq!(
            check(Check::NoLocalPaths, vec![("a", None, bad)]).len(),
            1,
            "{bad}"
        );
    }
}

#[test]
fn max_words_counts_the_words_of_the_body() {
    let body = "one two three";
    assert!(check(Check::MaxWords { max: 3 }, vec![("a", None, body)]).is_empty());
    assert_eq!(
        check(Check::MaxWords { max: 2 }, vec![("a", None, body)]),
        ["0:3 words, at most 2"]
    );
}

#[test]
fn exactly_one_top_level_comment() {
    assert!(
        check(
            Check::OneFinalComment,
            vec![("a", None, "x"), ("a", Some("c"), "y")]
        )
        .is_empty()
    );
    assert_eq!(
        check(
            Check::OneFinalComment,
            vec![("a", None, "x"), ("a", None, "y")]
        )
        .len(),
        2
    );
    assert!(check(Check::OneFinalComment, vec![]).is_empty());
}

const SPANISH_TEXT: &str = "Gracias por mergear. Agregué los hallazgos como criterios de aceptación en las descripciones de las partes siguientes, sin crear issues aparte. Quedó escrito que los cuatro deben estar corregidos antes de la parte E.";
const ENGLISH_TEXT: &str = "Thanks for merging. I added the findings as acceptance criteria in the descriptions of the next parts, without creating separate issues. It is written that all four must be fixed before part E, which is the one that reads records.";

#[test]
fn language_passes_spanish_and_fails_its_english_version() {
    let language = Check::Language {
        language: Language::Spanish,
        min_ratio: 0.6,
    };
    assert!(check(language.clone(), vec![("a", None, SPANISH_TEXT)]).is_empty());
    let found = check(language, vec![("a", None, ENGLISH_TEXT)]);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("expected language"), "{found:?}");
}

#[test]
fn language_ignores_code_and_short_bodies() {
    let language = Check::Language {
        language: Language::Spanish,
        min_ratio: 0.6,
    };
    let with_code =
        format!("{SPANISH_TEXT}\n```\nthe and of to in is are was were be been\n```\n`the and of`");
    assert!(check(language.clone(), vec![("a", None, &with_code)]).is_empty());
    assert!(check(language, vec![("a", None, "Done.")]).is_empty());
}

#[test]
fn build_validates_names_and_params() {
    let ok = |name, language, ratio, max| Check::build(name, language, ratio, max);
    assert_eq!(
        ok("no_local_paths", None, None, None),
        Ok(Check::NoLocalPaths)
    );
    assert_eq!(
        ok("max_words", None, None, Some(5)),
        Ok(Check::MaxWords { max: 5 })
    );
    for bad in [
        ok("shout", None, None, None),
        ok("no_local_paths", None, None, Some(1)),
        ok("header_valid", None, None, None),
        ok("max_words", None, None, None),
        ok("language", Some("fr"), Some(0.5), None),
        ok("language", Some("es"), None, None),
        ok("language", Some("es"), Some(1.5), None),
        ok("language", Some("es"), Some(0.5), Some(1)),
    ] {
        assert!(bad.is_err(), "{bad:?}");
    }
}
