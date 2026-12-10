//! Secret redaction: every text a record holds, before it is stored.

use super::{BranchEffect, Effects, RunRecord};

/// What replaces a secret.
pub const REDACTED: &str = "[redacted]";

/// Replaces every exact occurrence of each secret, in every text field of the record. Empty
/// secrets are ignored. Parts A to D handle no secret; the function is here so a later part adds
/// its token to the list and not a second code path.
pub fn redact(record: &mut RunRecord, secrets: &[String]) {
    let secrets: Vec<&str> = secrets
        .iter()
        .map(String::as_str)
        .filter(|s| !s.is_empty())
        .collect();
    if secrets.is_empty() {
        return;
    }
    let scrub = |text: &mut String| {
        for secret in &secrets {
            if text.contains(secret) {
                *text = text.replace(secret, REDACTED);
            }
        }
    };
    let scrub_all = |texts: &mut Vec<String>| texts.iter_mut().for_each(scrub);
    if let Some(label) = &mut record.label {
        scrub(label);
    }
    scrub(&mut record.case);
    for turn in &mut record.turns {
        scrub(&mut turn.role);
        scrub(&mut turn.outcome);
        turn.reason.iter_mut().for_each(scrub);
        scrub_all(&mut turn.tool_calls);
    }
    redact_effects(&mut record.effects, &scrub, &scrub_all);
    for judgment in &mut record.judgments {
        scrub(&mut judgment.reason);
    }
}

fn redact_effects(
    effects: &mut Effects,
    scrub: &dyn Fn(&mut String),
    scrub_all: &dyn Fn(&mut Vec<String>),
) {
    for change in &mut effects.status_changes {
        scrub(&mut change.from);
        scrub(&mut change.to);
    }
    scrub(&mut effects.final_status);
    effects.assignee.iter_mut().for_each(scrub);
    for comment in &mut effects.comments {
        scrub(&mut comment.author);
        comment.parent.iter_mut().for_each(scrub);
        scrub(&mut comment.body);
    }
    effects.metadata = std::mem::take(&mut effects.metadata)
        .into_iter()
        .map(|(mut key, mut value)| {
            scrub(&mut key);
            scrub(&mut value);
            (key, value)
        })
        .collect();
    scrub_all(&mut effects.created_issues);
    for pr in &mut effects.prs {
        scrub(&mut pr.title);
        pr.head.iter_mut().for_each(scrub);
        pr.base.iter_mut().for_each(scrub);
    }
    effects.branches = std::mem::take(&mut effects.branches)
        .into_iter()
        .map(|(mut name, mut branch): (String, BranchEffect)| {
            scrub(&mut name);
            scrub_all(&mut branch.changed);
            (name, branch)
        })
        .collect();
    scrub_all(&mut effects.unsupported_calls);
    effects.collect_error.iter_mut().for_each(scrub);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::evals::domain::{CommentEffect, Inputs, PrEffect, StatusMove, Turn};

    fn record(text: &str) -> RunRecord {
        let t = || text.to_owned();
        RunRecord {
            version: 1,
            case: t(),
            label: Some(t()),
            inputs: Inputs {
                case_blob: "b".into(),
                fixture_tree: "t".into(),
                brief_version: 1,
                rubric_version: 1,
                roles: BTreeMap::new(),
                workflow: "w".into(),
                runner: "scripted".into(),
                provider: None,
                provider_version: None,
                model: None,
                image: None,
            },
            turns: vec![Turn {
                role: t(),
                outcome: t(),
                exit_code: Some(0),
                duration_ms: 1,
                num_turns: None,
                usage: vec![],
                tool_calls: vec![t()],
                tool_calls_omitted: 0,
                reason: Some(t()),
            }],
            effects: Effects {
                status_changes: vec![StatusMove { from: t(), to: t() }],
                final_status: t(),
                assignee: Some(t()),
                comments: vec![CommentEffect {
                    author: t(),
                    parent: Some(t()),
                    body: format!("a {text} b {text}"),
                }],
                metadata: BTreeMap::from([(t(), t())]),
                created_issues: vec![t()],
                prs: vec![PrEffect {
                    title: t(),
                    head: Some(t()),
                    base: Some(t()),
                    draft: true,
                }],
                branches: BTreeMap::from([(
                    t(),
                    BranchEffect {
                        commits: 1,
                        changed: vec![t()],
                    },
                )]),
                unsupported_calls: vec![t()],
                collect_error: Some(t()),
            },
            judgments: vec![crate::evals::domain::Judgment {
                message: 0,
                criterion: "c".into(),
                verdict: crate::evals::domain::Verdict::Pass,
                reason: t(),
                grader: crate::evals::domain::JudgmentGrader {
                    provider: "p".into(),
                    model: "m".into(),
                    cli_version: "1".into(),
                    image: "sha256:x".into(),
                },
                rubric_version: 2,
                grader_prompt_version: 1,
                call: 0,
                usage: vec![],
            }],
        }
    }

    #[test]
    fn every_text_field_loses_the_secret() {
        let mut found = record("s3cret");
        redact(&mut found, &["s3cret".to_owned()]);
        let json = serde_json::to_string(&serde_json::json!({
            "label": found.label, "case": found.case, "turns": found.turns[0].role,
            "outcome": found.turns[0].outcome, "reason": found.turns[0].reason,
            "tool_calls": found.turns[0].tool_calls, "effects": {
                "status": found.effects.status_changes[0].from,
                "final": found.effects.final_status,
                "assignee": found.effects.assignee,
                "comment": found.effects.comments[0].body,
                "author": found.effects.comments[0].author,
                "parent": found.effects.comments[0].parent,
                "metadata": found.effects.metadata,
                "created": found.effects.created_issues,
                "pr": found.effects.prs[0].title,
                "head": found.effects.prs[0].head,
                "base": found.effects.prs[0].base,
                "branches": found.effects.branches,
                "unsupported": found.effects.unsupported_calls,
                "error": found.effects.collect_error,
            }, "judgments": found.judgments,
        }))
        .unwrap_or_default();
        assert!(!json.contains("s3cret"), "{json}");
        assert!(json.contains("a [redacted] b [redacted]"));
        let mut expected = record("[redacted]");
        expected.effects.comments[0].body = "a [redacted] b [redacted]".into();
        assert_eq!(found, expected);
    }

    #[test]
    fn no_secret_or_an_empty_one_changes_nothing() {
        let mut found = record("text");
        redact(&mut found, &[]);
        redact(&mut found, &[String::new()]);
        assert_eq!(found, record("text"));
    }

    #[test]
    fn several_secrets_and_partial_matches() {
        let mut found = record("one two");
        redact(&mut found, &["one".to_owned(), "two".to_owned()]);
        assert_eq!(found.case, "[redacted] [redacted]");
        let mut other = record("onetwo");
        redact(&mut other, &["one two".to_owned()]);
        assert_eq!(other.case, "onetwo");
    }
}
