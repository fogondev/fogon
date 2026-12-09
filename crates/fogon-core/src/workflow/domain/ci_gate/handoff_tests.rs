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
