use super::*;
use crate::evals::domain::MessageHeader;
use crate::factory::domain::{RemoteId, Timestamp};
use crate::workflow::domain::{Author, AuthorKind, ThreadComment};

fn by(agent: &str, body: &str, at: i64) -> ThreadComment {
    ThreadComment {
        author: Author {
            kind: AuthorKind::Agent,
            id: RemoteId::new(agent).unwrap(),
        },
        body: body.to_owned(),
        at: Timestamp(at),
        attachments: 0,
        updated_at: None,
        revision: None,
    }
}

fn verdict(result: &str, transition: &str) -> String {
    format!(
        "```yaml\nfogon: verdict\ngate: integration\nresult: {result}\ntransition: {transition}\n```\n"
    )
}

#[test]
fn metadata_counts_and_unreadable_values_count_as_the_limit() {
    assert_eq!(RejectsMetadata::Missing.count(), 0);
    assert_eq!(RejectsMetadata::Number(2).count(), 2);
    assert_eq!(RejectsMetadata::Text("1".into()).count(), 1);
    assert_eq!(RejectsMetadata::Text("1000".into()).count(), 1000);
    for unreadable in [
        RejectsMetadata::Text("abc".into()),
        RejectsMetadata::Text("-1".into()),
        RejectsMetadata::Text(String::new()),
        RejectsMetadata::Number(1001),
        RejectsMetadata::Other,
    ] {
        assert_eq!(unreadable.count(), REJECT_LIMIT, "{unreadable:?}");
    }
}

#[test]
fn the_count_comes_from_the_gates_own_verdicts() {
    let gate = RemoteId::new("gate").unwrap();
    let rejected = verdict("rejected", "integration -> in_dev");
    let comments = [
        by("gate", &rejected, 1),
        by("gate", &rejected, 2),
        // Another agent posting a look-alike is not counted.
        by("dev", &rejected, 3),
        // A note is neither counted nor a reset point.
        by("gate", "```yaml\nfogon: note\n```\n", 4),
    ];
    assert_eq!(rejections_in(&comments, &gate), 2);
    // The metadata reset to 0 by someone else cannot lower it: the next rejection is the third.
    assert_eq!(next_count(2, &RejectsMetadata::Number(0)), 3);
    assert_eq!(next_count(0, &RejectsMetadata::Missing), 1);
    assert_eq!(next_count(1, &RejectsMetadata::Number(1)), 2);
    assert_eq!(next_count(0, &RejectsMetadata::Other), 3);
}

#[test]
fn a_blocked_verdict_is_the_reset_point() {
    let gate = RemoteId::new("gate").unwrap();
    let rejected = verdict("rejected", "integration -> in_dev");
    let blocked = verdict("rejected", "integration -> blocked");
    let comments = [
        by("gate", &rejected, 1),
        by("gate", &rejected, 2),
        by("gate", &blocked, 3),
        by("gate", &rejected, 4),
    ];
    assert_eq!(rejections_in(&comments, &gate), 1);
}

fn rejection() -> Rejection {
    let mut r = no_handoff();
    r.pending.push("lint".into());
    r
}

#[test]
fn a_rejected_verdict_has_a_header_the_next_evaluation_can_read() {
    let rejection = rejection();
    let facts = VerdictFacts {
        key: "FOGO-1",
        head: Some("0123456789abcdef0123456789abcdef01234567"),
        pr: Some(12),
        handoff_at: Some(Timestamp(1_700_000_000_000)),
        outcome: Outcome::Rejected {
            rejections: 3,
            back: "in_dev",
            blocked: true,
        },
        rejection: &rejection,
        ignored: &[],
        from_test_suite: false,
        criteria: None,
        accepted_from: None,
    };
    let text = verdict_comment(&facts);
    let header = MessageHeader::parse(&text).unwrap();
    assert_eq!(header.kind, "verdict");
    assert_eq!(header.to, ["developer"]);
    assert_eq!(header.result.as_deref(), Some("rejected"));
    assert_eq!(header.transition.as_deref(), Some("integration -> blocked"));
    assert!(text.contains("rejections: 3"));
    assert!(text.contains("limit (3) was reached"));
    assert!(text.contains("Still pending: `lint`"));
    let suite = verdict_comment(&VerdictFacts {
        from_test_suite: true,
        criteria: None,
        outcome: Outcome::Rejected {
            rejections: 1,
            back: "test_suite",
            blocked: false,
        },
        ..facts.clone()
    });
    assert!(suite.contains("to: [qa]") && suite.contains("integration -> test_suite"));
}

#[test]
fn an_approved_verdict_goes_to_the_ciso_and_has_no_counter() {
    let none = Rejection::default();
    let text = verdict_comment(&VerdictFacts {
        key: "FOGO-1",
        head: Some("0123456789abcdef0123456789abcdef01234567"),
        pr: Some(12),
        handoff_at: None,
        outcome: Outcome::Approved,
        rejection: &none,
        ignored: &["check x from y was ignored: not the required source".to_owned()],
        from_test_suite: false,
        criteria: None,
        accepted_from: None,
    });
    assert!(text.contains("to: [ciso]") && text.contains("integration -> security_review"));
    assert!(!text.contains("rejections:"));
    assert!(text.contains("was ignored"));
}

#[test]
fn yaml_values_are_quoted_and_the_comment_is_capped() {
    assert_eq!(yaml_quote("a\"b\\c\nd\u{1b}"), "\"a\\\"b\\\\c\\nd\\u001b\"");
    let mut huge = no_handoff();
    huge.findings[0].issue = "x".repeat(MAX_COMMENT_BYTES * 2);
    let text = verdict_comment(&VerdictFacts {
        key: "FOGO-1",
        head: None,
        pr: None,
        handoff_at: None,
        outcome: Outcome::Rejected {
            rejections: 1,
            back: "in_dev",
            blocked: false,
        },
        rejection: &huge,
        ignored: &[],
        from_test_suite: false,
        criteria: None,
        accepted_from: None,
    });
    assert!(text.len() <= MAX_COMMENT_BYTES);
    assert!(error_note("FOGO-1", "boom `x`").contains("boom x"));
}

#[test]
fn an_accepted_later_head_is_named_in_the_approval() {
    let none = Rejection::default();
    let text = verdict_comment(&VerdictFacts {
        key: "FOGO-1",
        head: Some("b".repeat(40).as_str()),
        pr: Some(12),
        handoff_at: None,
        outcome: Outcome::Approved,
        rejection: &none,
        ignored: &[],
        from_test_suite: false,
        criteria: None,
        accepted_from: Some("a".repeat(40).as_str()),
    });
    let (a, b) = ("a".repeat(40), "b".repeat(40));
    assert!(text.contains(&format!("head: {b}")));
    assert!(text.contains(&format!(
        "head {b} accepted: only .fogon/reviews/ changed since the handed-off {a} (D84)"
    )));
}
