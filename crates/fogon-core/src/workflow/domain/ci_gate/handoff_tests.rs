use std::fmt::Write;

use super::*;
use crate::factory::domain::{RemoteId, Timestamp};
use crate::workflow::domain::{Author, AuthorKind, ThreadComment};

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn comment(kind: AuthorKind, at: i64, body: &str) -> ThreadComment {
    ThreadComment {
        author: Author {
            kind,
            id: RemoteId::new("a").unwrap(),
        },
        body: body.to_owned(),
        at: Timestamp(at),
        attachments: 0,
        updated_at: None,
        revision: None,
    }
}

fn handoff_body(extra: &str) -> String {
    format!(
        "```yaml\nfogon: handoff\nfrom: Dev (developer)\nto: [ci-gate]\ntask: FOGO-1\ntransition: in_dev -> integration\nhead: {HEAD}\npr: 12\n{extra}```\nText"
    )
}

#[test]
fn reads_the_newest_valid_handoff() {
    let comments = [
        comment(AuthorKind::Agent, 1, &handoff_body("")),
        comment(
            AuthorKind::Member,
            5,
            &handoff_body("").replace("pr: 12", "pr: 13"),
        ),
        comment(AuthorKind::Agent, 3, "not a header"),
    ];
    let found = newest_handoff(&comments, "FOGO-1").unwrap();
    assert_eq!((found.head.as_deref(), found.pr), (Some(HEAD), Some(13)));
    assert!(!found.from_test_suite());
}

#[test]
fn other_tasks_transitions_and_authors_are_skipped() {
    let other_task = handoff_body("").replace("FOGO-1", "FOGO-2");
    let other_move = handoff_body("").replace("in_dev -> integration", "in_dev -> qa");
    let comments = [
        comment(AuthorKind::Agent, 1, &other_task),
        comment(AuthorKind::Agent, 2, &other_move),
        comment(AuthorKind::Other("system".into()), 3, &handoff_body("")),
    ];
    assert_eq!(newest_handoff(&comments, "FOGO-1"), None);
    let suite = handoff_body("").replace("in_dev -> integration", "test_suite -> integration");
    let found = newest_handoff(&[comment(AuthorKind::Agent, 1, &suite)], "FOGO-1").unwrap();
    assert!(found.from_test_suite());
}

#[test]
fn a_handoff_without_a_valid_head_or_pr_is_found_but_incomplete() {
    for body in [
        handoff_body("").replace(HEAD, "ABCDEF"),
        handoff_body("").replace("pr: 12", "pr: 0"),
        handoff_body("").replace("pr: 12", "pr: twelve"),
        handoff_body("").replace(&format!("head: {HEAD}\n"), ""),
        handoff_body("").replace(HEAD, &HEAD.to_uppercase()),
    ] {
        let found = newest_handoff(&[comment(AuthorKind::Agent, 1, &body)], "FOGO-1").unwrap();
        assert!(!found.is_complete(), "{body}");
    }
}

#[test]
fn criteria_entries_are_read_and_counted() {
    let extra = "criteria:\n  - ac: AC1\n    test: \"fogon-core a::b\"\n  - ac: AC2\n    not_run: \"human\"\n";
    let HeaderRead::Valid(header) = read_header(&handoff_body(extra)) else {
        panic!("valid");
    };
    assert_eq!(header.criteria, 2);
    assert_eq!(header.scalar("pr"), Some("12"));
}

#[test]
fn the_strict_reader_refuses_everything_outside_its_subset() {
    for extra in [
        "a: &anchor x\n",
        "a: *alias\n",
        "a: !!str x\n",
        "<<: x\n",
        "a:\n  nested: 1\n",
        "a: {b: 1}\n",
        "a: |\n  text\n",
        "to: [x, y]\nto: [z]\n",
        "criteria:\n  - ac: AC1\n    other: x\n",
        "criteria:\n  - ac: AC1\n    test: &x y\n",
        "criteria:\n  - test: y\n",
        "a: \"unterminated\n",
    ] {
        assert_eq!(
            read_header(&handoff_body(extra)),
            HeaderRead::Invalid,
            "{extra}"
        );
    }
    assert_eq!(read_header("plain text"), HeaderRead::Absent);
    assert_eq!(
        read_header("```rust\nfogon: handoff\n```"),
        HeaderRead::Absent
    );
}

#[test]
fn an_invalid_handoff_is_still_a_handoff_without_head_or_pr() {
    let bad = handoff_body("a: &anchor x\n");
    let found = newest_handoff(&[comment(AuthorKind::Agent, 1, &bad)], "FOGO-1").unwrap();
    assert!(!found.is_complete());
}

#[test]
fn the_header_is_capped_at_1000_lines_and_64_kib() {
    let mut many = String::new();
    for i in 0..1000 {
        writeln!(many, "k{i}: v").unwrap();
    }
    assert_eq!(read_header(&handoff_body(&many)), HeaderRead::Invalid);
    let long = format!("summary: {}\n", "x".repeat(MAX_HEADER_BYTES));
    assert_eq!(read_header(&handoff_body(&long)), HeaderRead::Invalid);
    // 200 criteria entries of 3 lines plus the other fields fit.
    let mut entries = String::new();
    for i in 0..200 {
        write!(entries, "  - ac: AC{i}\n    test: \"fogon-core a::b{i}\"\n").unwrap();
    }
    let body = handoff_body(&format!("criteria:\n{entries}"));
    let HeaderRead::Valid(header) = read_header(&body) else {
        panic!("200 entries are valid");
    };
    assert_eq!(header.criteria, 200);
}

/// The guard reads verdicts with the relaxed reader. The CI gate writes `criteria: {passed: N,
/// not_run: M}` and the CISO `scanners: {...}`: a flow map in a field the guard never reads must
/// not hide the verdict's `head` (FOGO-190 stayed in `security_review`: "the integrated head is
/// unknown").
#[test]
fn a_verdict_with_a_flow_map_field_is_still_read_with_its_head() {
    let gate = "```yaml\nfogon: verdict\nfrom: CI gate (ci-gate)\nto: [ciso]\ntask: FOGO-190\n\
                gate: integration\nresult: approved\ntransition: integration -> security_review\n\
                criteria: {passed: 8, not_run: 1}\nhead: 5945f16fc9364420e4fc533bf536fd7329288617\n\
                pr: 162\nhandoff: 2026-12-09T13:09:06Z\n```\n\nCI gate: every required check passed.";
    let ciso = "```yaml\nfogon: verdict\nfrom: CISO (ciso)\nto: [devops]\ntask: FOGO-189\n\
                gate: security_review\nresult: approved\n\
                transition: security_review -> ready_for_human\n\
                artifacts: [.fogon/reviews/FOGO-189-security.md]\n\
                scanners: {run: 48276325574, gitleaks: pass, semgrep: pass, trivy: pass}\n\
                findings:\n  - id: N1\n    severity: non-blocking\n```\n";
    for (body, head) in [
        (gate, Some("5945f16fc9364420e4fc533bf536fd7329288617")),
        (ciso, None),
    ] {
        let HeaderRead::Valid(header) = read_message_header(body) else {
            panic!("not read: {body}");
        };
        assert_eq!(header.scalar("fogon"), Some("verdict"));
        assert_eq!(header.scalar("result"), Some("approved"));
        assert_eq!(header.scalar("head"), head);
    }
}

/// The strict handoff reader keeps refusing a flow map.
#[test]
fn the_strict_reader_still_refuses_a_flow_map() {
    let body = "```yaml\nfogon: handoff\ntask: FOGO-1\nextra: {a: b}\n```\n";
    assert!(!matches!(read_header(body), HeaderRead::Valid(_)));
}
