use super::*;
use crate::evals::domain::MessageHeader;
use crate::workflow::domain::MessageKind;

fn fields(kind: MessageKind) -> HeaderFields {
    HeaderFields {
        kind,
        from: "Ana (developer)".to_owned(),
        to: vec!["ci-gate".to_owned()],
        task: "FOGO-1".to_owned(),
        ..HeaderFields::default()
    }
}

fn handoff() -> HeaderFields {
    HeaderFields {
        transition: Some("in_dev -> integration".to_owned()),
        head: Some("0123456789abcdef0123456789abcdef01234567".to_owned()),
        pr: Some(12),
        artifacts: vec![
            "https://github.com/o/r/pull/12".to_owned(),
            ".fogon/specs/FOGO-1.md".to_owned(),
        ],
        ..fields(MessageKind::Handoff)
    }
}

#[test]
fn a_written_handoff_reads_back_with_the_same_fields() {
    let message = compose_message(&handoff(), "Done.\n", "developer").unwrap();
    assert!(message.starts_with("```yaml\nfogon: handoff\nfrom: Ana (developer)\n"));
    assert!(message.ends_with("```\n\nDone.\n"), "{message}");
    let HeaderRead::Valid(strict) = read_message_header(&message) else {
        panic!("not valid: {message}");
    };
    assert_eq!(strict.scalar("fogon"), Some("handoff"));
    assert_eq!(strict.scalar("pr"), Some("12"));
    assert_eq!(strict.scalar("task"), Some("FOGO-1"));
    let (header, rest) = MessageHeader::split(&message);
    let header = header.unwrap();
    assert_eq!(header.kind, "handoff");
    assert_eq!(header.from, "Ana (developer)");
    assert_eq!(header.to, ["ci-gate"]);
    assert_eq!(header.transition.as_deref(), Some("in_dev -> integration"));
    assert_eq!(header.head.as_deref(), Some(HEAD));
    assert_eq!(
        header.artifacts,
        ["https://github.com/o/r/pull/12", ".fogon/specs/FOGO-1.md"]
    );
    assert_eq!(rest.trim(), "Done.");
}

const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

#[test]
fn every_kind_reads_back() {
    for kind in MessageKind::ALL {
        let mut f = fields(kind);
        match kind {
            MessageKind::Handoff => f.transition = Some("a -> b".to_owned()),
            MessageKind::Question => f.to = vec!["chief-of-staff".to_owned()],
            MessageKind::Verdict => {
                f.gate = Some("security_review".to_owned());
                f.result = Some("rejected".to_owned());
                f.to = vec!["developer".to_owned(), "architect".to_owned()];
            }
            MessageKind::Note => {}
        }
        let message = compose_message(&f, "text", "developer").unwrap();
        assert!(matches!(
            read_message_header(&message),
            HeaderRead::Valid(_)
        ));
        let header = MessageHeader::parse(&message).unwrap();
        assert_eq!(header.kind, kind.as_str());
        assert_eq!(header.to, f.to);
        assert_eq!(header.gate, f.gate);
        assert_eq!(header.result, f.result);
    }
}

#[test]
fn extra_scalars_and_a_block_are_written_and_quoted_when_needed() {
    let mut f = fields(MessageKind::Verdict);
    f.extra = vec![
        ("reply_to".to_owned(), "card-1".to_owned()),
        ("why".to_owned(), "a: b #c".to_owned()),
    ];
    f.blocks = Some("findings:\n  - id: F1\n    issue: \"x\"\n".to_owned());
    let message = compose_message(&f, "", "ciso").unwrap();
    assert!(message.contains("why: \"a: b #c\"\n"), "{message}");
    let HeaderRead::Valid(strict) = read_message_header(&message) else {
        panic!("{message}");
    };
    assert_eq!(strict.scalar("reply_to"), Some("card-1"));
    assert_eq!(strict.scalar("why"), Some("a: b #c"));
}

#[test]
fn refuses_what_the_rubric_refuses() {
    let cases: [(HeaderFields, &str); 6] = [
        (
            HeaderFields {
                transition: None,
                ..handoff()
            },
            "a handoff needs a transition",
        ),
        (
            HeaderFields {
                transition: Some("a -> b".to_owned()),
                ..fields(MessageKind::Note)
            },
            "a note has no transition",
        ),
        (
            HeaderFields {
                to: vec![],
                ..handoff()
            },
            "header lacks to",
        ),
        (
            HeaderFields {
                from: String::new(),
                ..handoff()
            },
            "header lacks from",
        ),
        (
            fields(MessageKind::Question),
            "a question goes to chief-of-staff",
        ),
        (
            HeaderFields {
                head: Some("XYZ".to_owned()),
                ..handoff()
            },
            "head must be 7 to 40 lowercase hex characters",
        ),
    ];
    for (f, reason) in cases {
        assert_eq!(compose_message(&f, "x", "developer").unwrap_err(), reason);
    }
}

#[test]
fn refuses_what_the_guard_cannot_read() {
    let bad_key = HeaderFields {
        extra: vec![("bad key".to_owned(), "x".to_owned())],
        ..handoff()
    };
    let repeated = HeaderFields {
        extra: vec![("task".to_owned(), "FOGO-2".to_owned())],
        ..handoff()
    };
    let newline = HeaderFields {
        extra: vec![("why".to_owned(), "a\nb".to_owned())],
        ..handoff()
    };
    let nested = HeaderFields {
        blocks: Some("a:\n  b:\n    - c\n```\nfogon: x\n".to_owned()),
        ..handoff()
    };
    let duplicate = HeaderFields {
        blocks: Some("pr: 3\n".to_owned()),
        ..handoff()
    };
    for f in [bad_key, repeated, newline, nested, duplicate] {
        let error = compose_message(&f, "x", "developer").unwrap_err();
        assert!(!error.contains('\n'), "{error}");
    }
}

#[test]
fn a_plain_value_is_never_quoted_and_a_core_field_that_needs_quotes_is_refused() {
    let f = HeaderFields {
        from: "Ana: x (developer)".to_owned(),
        ..handoff()
    };
    assert_eq!(
        compose_message(&f, "x", "developer").unwrap_err(),
        "from cannot be written as a plain value"
    );
}
