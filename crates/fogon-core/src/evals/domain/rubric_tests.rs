//! Each built-in check with a passing and a failing message.

use std::collections::BTreeMap;

use super::*;
use crate::evals::domain::{BranchEffect, StatusMove};

fn effects(comments: Vec<(&str, Option<&str>, &str)>) -> Effects {
    Effects {
        status_changes: vec![StatusMove {
            from: "todo".into(),
            to: "spec_ready".into(),
        }],
        final_status: "spec_ready".into(),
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

fn check(check: Check, kinds: Option<&[&str]>, comments: Vec<(&str, Option<&str>, &str)>) -> Found {
    let rubric = Rubric {
        version: 1,
        changelog: vec![],
        grader: None,
        criteria: vec![Criterion {
            id: "c".into(),
            applies_to: AppliesTo {
                kinds: kinds.map(|k| k.iter().map(|s| (*s).to_owned()).collect()),
                addressed_to_human: None,
            },
            kind: CriterionKind::Check(check),
        }],
    };
    Found(
        evaluate(&rubric, "EVAL-1", &effects(comments))
            .into_iter()
            .map(|f| format!("{}:{}", f.message, f.reason))
            .collect(),
    )
}

const HANDOFF: &str = "```yaml\nfogon: handoff\nfrom: A (architect)\nto: [ciso]\ntask: EVAL-1\ntransition: todo -> spec_ready\nartifacts: [.fogon/specs/EVAL-1.md, https://x.invalid/pull/1]\n```\nDone.";

#[test]
fn header_valid_accepts_a_good_handoff() {
    assert!(check(Check::HeaderValid, None, vec![("architect", None, HANDOFF)]).is_empty());
}

/// The guard counts a message only when its header is a fenced `yaml` block it can read (FOGO-190:
/// a bare `fogon: handoff` header was posted twice and the move was refused), so the rubric does too.
#[test]
fn header_valid_rejects_a_header_the_guard_does_not_read() {
    let bare = HANDOFF.replace("```yaml\n", "").replace("```\n", "\n");
    let unlabelled = HANDOFF.replace("```yaml", "```");
    for body in [bare.as_str(), unlabelled.as_str()] {
        let failures = check(Check::HeaderValid, None, vec![("architect", None, body)]);
        assert_eq!(failures.len(), 1, "{body}");
        assert!(
            failures[0].contains("fenced ```yaml block"),
            "{}",
            failures[0]
        );
    }
}

#[test]
fn header_valid_rejects_each_broken_header() {
    let bad = [
        ("no header here", "no header"),
        (
            &HANDOFF.replace("task: EVAL-1", "task: EVAL-9"),
            "task EVAL-9 is not the issue EVAL-1",
        ),
        (
            &HANDOFF.replace("from: A (architect)\n", ""),
            "header lacks from",
        ),
        (
            &HANDOFF.replace("fogon: handoff", "fogon: shout"),
            "unknown kind shout",
        ),
        (
            &HANDOFF.replace("transition: todo -> spec_ready\n", ""),
            "a handoff needs a transition",
        ),
        (
            &HANDOFF.replace("handoff", "note"),
            "a note has no transition",
        ),
        (
            &HANDOFF
                .replace("handoff", "question")
                .replace("transition: todo -> spec_ready\n", ""),
            "a question goes to chief-of-staff",
        ),
    ];
    for (body, reason) in bad {
        assert_eq!(
            check(Check::HeaderValid, None, vec![("architect", None, body)]),
            [format!("0:{reason}")],
            "{body}"
        );
    }
}

#[test]
fn a_question_by_the_chief_of_staff_may_go_to_the_human() {
    let body =
        "```yaml\nfogon: question\nfrom: C (chief-of-staff)\nto: [human]\ntask: EVAL-1\n```\nHola";
    assert!(
        check(
            Check::HeaderValid,
            None,
            vec![("chief-of-staff", None, body)]
        )
        .is_empty()
    );
}

#[test]
fn a_header_inside_a_code_block_later_in_the_body_does_not_count() {
    let body = "Intro.\n\n```yaml\nfogon: note\nfrom: x\nto: [y]\ntask: EVAL-1\n```\n";
    assert_eq!(
        check(Check::HeaderValid, None, vec![("architect", None, body)]),
        ["0:no header"]
    );
}

#[test]
fn kinds_filter_skips_other_kinds_but_not_headerless_messages() {
    let note = "```yaml\nfogon: note\nfrom: x\nto: [y]\ntask: EVAL-9\n```\n";
    let found = check(
        Check::HeaderValid,
        Some(&["handoff"]),
        vec![("a", None, note), ("a", None, "plain")],
    );
    assert_eq!(found, ["1:no header"]);
}

#[test]
fn transition_matches_the_status_the_run_changed() {
    assert!(check(Check::TransitionMatches, None, vec![("a", None, HANDOFF)]).is_empty());
    let other = HANDOFF.replace("todo -> spec_ready", "todo -> in_dev");
    assert_eq!(
        check(Check::TransitionMatches, None, vec![("a", None, &other)]),
        ["0:transition todo -> in_dev was not made by the run"]
    );
}

#[test]
fn artifacts_must_be_on_a_changed_branch_and_links_are_skipped() {
    assert!(check(Check::ArtifactsExist, None, vec![("a", None, HANDOFF)]).is_empty());
    let other = HANDOFF.replace("EVAL-1.md,", "missing.md,");
    assert_eq!(
        check(Check::ArtifactsExist, None, vec![("a", None, &other)]),
        ["0:artifacts not on a pushed branch: .fogon/specs/missing.md"]
    );
}

#[test]
fn local_paths_are_rejected() {
    assert!(
        check(
            Check::NoLocalPaths,
            None,
            vec![("a", None, "see src/lib.rs")]
        )
        .is_empty()
    );
    for bad in [
        "/Users/x/a",
        "in /home/x",
        "/tmp/a",
        "/private/a",
        "C:\\a",
        "file:///a",
    ] {
        assert_eq!(
            check(Check::NoLocalPaths, None, vec![("a", None, bad)]).len(),
            1,
            "{bad}"
        );
    }
}

#[test]
fn max_words_counts_the_text_after_the_header() {
    let body = "```yaml\nfogon: note\n```\none two three";
    assert!(check(Check::MaxWords { max: 3 }, None, vec![("a", None, body)]).is_empty());
    assert_eq!(
        check(Check::MaxWords { max: 2 }, None, vec![("a", None, body)]),
        ["0:3 words, at most 2"]
    );
}

#[test]
fn exactly_one_top_level_comment() {
    assert!(
        check(
            Check::OneFinalComment,
            None,
            vec![("a", None, "x"), ("a", Some("c"), "y")]
        )
        .is_empty()
    );
    assert_eq!(
        check(
            Check::OneFinalComment,
            None,
            vec![("a", None, "x"), ("a", None, "y")]
        )
        .len(),
        2
    );
    assert!(check(Check::OneFinalComment, None, vec![]).is_empty());
}

const SPANISH_TEXT: &str = "Gracias por mergear. Agregué los hallazgos como criterios de aceptación en las descripciones de las partes siguientes, sin crear issues aparte. Quedó escrito que los cuatro deben estar corregidos antes de la parte E.";
const ENGLISH_TEXT: &str = "Thanks for merging. I added the findings as acceptance criteria in the descriptions of the next parts, without creating separate issues. It is written that all four must be fixed before part E, which is the one that reads records.";

#[test]
fn language_passes_spanish_and_fails_its_english_version() {
    let language = Check::Language {
        language: Language::Spanish,
        min_ratio: 0.6,
    };
    assert!(check(language.clone(), None, vec![("a", None, SPANISH_TEXT)]).is_empty());
    let found = check(language, None, vec![("a", None, ENGLISH_TEXT)]);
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
    assert!(check(language.clone(), None, vec![("a", None, &with_code)]).is_empty());
    assert!(check(language, None, vec![("a", None, "Done.")]).is_empty());
}

#[test]
fn addressed_to_human_selects_by_header_or_chief_of_staff_question() {
    let rubric = |want| Rubric {
        version: 1,
        changelog: vec![],
        grader: None,
        criteria: vec![Criterion {
            id: "c".into(),
            applies_to: AppliesTo {
                kinds: None,
                addressed_to_human: Some(want),
            },
            kind: CriterionKind::Check(Check::MaxWords { max: 0 }),
        }],
    };
    let to_human = "```yaml\nfogon: note\nto: [human]\n```\nwords";
    let question = "```yaml\nfogon: question\nto: [x]\n```\nwords";
    let comments = vec![
        ("architect", None, to_human),
        ("chief-of-staff", None, question),
        ("architect", None, question),
    ];
    let messages = |want| -> Vec<usize> {
        evaluate(&rubric(want), "EVAL-1", &effects(comments.clone()))
            .iter()
            .map(|f| f.message)
            .collect()
    };
    assert_eq!(messages(true), [0, 1]);
    assert_eq!(messages(false), [2]);
}

#[test]
fn build_validates_names_and_params() {
    let ok = |name, language, ratio, max| Check::build(name, language, ratio, max);
    assert_eq!(ok("header_valid", None, None, None), Ok(Check::HeaderValid));
    assert_eq!(
        ok("max_words", None, None, Some(5)),
        Ok(Check::MaxWords { max: 5 })
    );
    for bad in [
        ok("shout", None, None, None),
        ok("header_valid", None, None, Some(1)),
        ok("max_words", None, None, None),
        ok("language", Some("fr"), Some(0.5), None),
        ok("language", Some("es"), None, None),
        ok("language", Some("es"), Some(1.5), None),
        ok("language", Some("es"), Some(0.5), Some(1)),
    ] {
        assert!(bad.is_err(), "{bad:?}");
    }
}
