use std::fmt::Write as _;

use super::criteria::{LogFacts, read_log};
use super::*;

const A: &str = "fogon-core workflow::domain::ci_gate_tests::approves";
const B: &str = "fogon-cli::gate gate_blocks";

fn raw(ac: &str, test: Option<&str>, not_run: Option<&str>) -> RawCriterion {
    RawCriterion {
        ac: ac.to_owned(),
        test: test.map(str::to_owned),
        not_run: not_run.map(str::to_owned),
        repeated: false,
    }
}

fn mapping(entries: &[(&str, &str)]) -> Vec<Criterion> {
    let raws: Vec<RawCriterion> = entries
        .iter()
        .map(|(ac, test)| raw(ac, Some(test), None))
        .collect();
    parse_mapping(&raws).unwrap()
}

/// Output shaped like `make test` in CI (timestamps, ANSI colors, nextest's counter), written by
/// hand, not captured from a real job.
fn fixture(passes: &[&str], summary_passed: usize) -> String {
    let mut out = String::from(
        "2026-12-08T10:00:00.1234567Z \u{1b}[32;1m     Starting\u{1b}[0m 3 tests across 2 binaries (1 skipped)\n",
    );
    for (i, pass) in passes.iter().enumerate() {
        let n = i + 1;
        writeln!(
            out,
            "2026-12-08T10:00:01.{n:07}Z \u{1b}[32;1m        PASS\u{1b}[0m [   0.0{n}2s] ({n:>2}/3) \u{1b}[35m{}\u{1b}[0m",
            pass.replace(' ', "\u{1b}[0m \u{1b}[35m")
        )
        .unwrap();
    }
    writeln!(
        out,
        "2026-12-08T10:00:02.0000000Z \u{1b}[32;1m     Summary\u{1b}[0m [   0.123s] 3 tests run: {summary_passed} passed, 1 skipped"
    )
    .unwrap();
    out
}

fn judge(entries: &[(&str, &str)], logs: &[LogRead<'_>]) -> CriteriaReport {
    check_mapping(&mapping(entries), logs)
}

fn issues(report: &CriteriaReport) -> Vec<&str> {
    report.findings.iter().map(|f| f.0.as_str()).collect()
}

#[test]
fn ac34_every_listed_test_with_a_pass_line_approves_and_counts() {
    let log = fixture(&[A, B], 2);
    let report = judge(&[("AC1", A), ("AC2", B)], &[LogRead::Text(&log)]);
    assert_eq!(report.findings.len(), 0, "{:?}", report.findings);
    assert_eq!((report.passed, report.not_run), (2, 0));
    let table = report.table();
    assert!(
        table.contains(
            "| AC1 | `fogon-core workflow::domain::ci_gate_tests::approves` | PASS (CI) |"
        )
    );
}

/// Specs number design criteria `ACD1`, `ACD2`... (FOGO-151): one capital letter may lead the number.
#[test]
fn a_criterion_id_may_carry_one_capital_letter_before_its_number() {
    for good in ["ACD1", "ACD3", "ACX12b"] {
        assert!(parse_mapping(&[raw(good, Some(A), None)]).is_ok(), "{good}");
    }
    for bad in ["ACDE1", "ACd1", "ACD", "ACD12345"] {
        assert!(parse_mapping(&[raw(bad, Some(A), None)]).is_err(), "{bad}");
    }
}

#[test]
fn ac35_a_mapping_outside_its_rules_is_invalid() {
    let ok = raw("AC1", Some(A), None);
    assert!(parse_mapping(std::slice::from_ref(&ok)).is_ok());
    assert!(parse_mapping(&[]).is_err());
    assert!(parse_mapping(&vec![ok.clone(); 201]).is_err());
    assert!(parse_mapping(&vec![ok.clone(); 200]).is_ok());
    for bad in [
        raw("AC1", Some(A), Some("both")),
        raw("AC1", None, None),
        raw("ac1", Some(A), None),
        raw("AC12345", Some(A), None),
        raw("AC1B", Some(A), None),
        raw("AC", Some(A), None),
        raw("AC1", Some("no-name-here"), None),
        raw("AC1", Some("a b c"), None),
        raw("AC1", Some("bad/bin name"), None),
        raw("AC1", Some("a::b::c name"), None),
        raw("AC1", Some("a name-with-dash"), None),
        raw("AC1", None, Some("")),
        raw("AC1", None, Some(&"x".repeat(201))),
        raw("AC1", None, Some("line\nbreak")),
        RawCriterion {
            repeated: true,
            ..ok
        },
    ] {
        assert!(
            parse_mapping(std::slice::from_ref(&bad)).is_err(),
            "{bad:?}"
        );
    }
    for good in [
        raw("AC37b", Some("fogon-core::bin tests::a_b"), None),
        raw("AC9", None, Some(&"x".repeat(200))),
    ] {
        assert!(
            parse_mapping(std::slice::from_ref(&good)).is_ok(),
            "{good:?}"
        );
    }
}

fn message(entries: &[RawCriterion]) -> String {
    parse_mapping(entries).unwrap_err().to_string()
}

const AC_RULE: &str = "`^AC[A-Z]?[0-9]{1,4}[a-z]?$`";

#[test]
fn ac1_every_reason_has_its_one_line_message() {
    let ok = raw("AC1", Some(A), None);
    assert_eq!(message(&[]), "criteria has no entries");
    assert_eq!(
        message(&vec![ok.clone(); 201]),
        "criteria has 201 entries, at most 200"
    );
    let cases = [
        (
            raw("ACDE1", Some(A), None),
            format!("ac must match {AC_RULE}"),
        ),
        (
            RawCriterion {
                repeated: true,
                ..ok.clone()
            },
            "test or not_run is written twice".to_owned(),
        ),
        (
            raw("AC1", Some(A), Some("x")),
            "has both test and not_run, needs exactly one".to_owned(),
        ),
        (
            raw("AC1", None, None),
            "has neither test nor not_run, needs exactly one".to_owned(),
        ),
        (
            raw("AC1", Some("nospace"), None),
            "test must be \"<binary id> <test name>\"".to_owned(),
        ),
        (
            raw("AC1", Some("bad/bin name"), None),
            "test binary id must match `^[A-Za-z0-9_-]{1,100}(::[A-Za-z0-9_-]{1,100})?$`"
                .to_owned(),
        ),
        (
            raw("AC1", Some("bin bad-name"), None),
            "test name must match `^[A-Za-z0-9_:]{1,300}$`".to_owned(),
        ),
        (raw("AC1", None, Some("")), "not_run is empty".to_owned()),
        (
            raw("AC1", None, Some(&"x".repeat(201))),
            "not_run is over 200 characters".to_owned(),
        ),
        (
            raw("AC1", None, Some("a\nb")),
            "not_run has a control character or line break".to_owned(),
        ),
    ];
    for (bad, expected) in cases {
        let id = if bad.ac == "ACDE1" { "ACDE1" } else { "AC1" };
        assert_eq!(message(&[bad]), format!("entry 1 (`{id}`): {expected}"));
    }
}

#[test]
fn ac2_the_first_invalid_entry_is_named_with_a_one_based_index() {
    let ok = raw("AC1", Some(A), None);
    let entries = [
        ok.clone(),
        ok.clone(),
        raw("AC3", None, Some("")),
        ok,
        raw("ACDE5", Some(A), None),
    ];
    assert_eq!(message(&entries), "entry 3 (`AC3`): not_run is empty");
}

#[test]
fn ac3_within_one_entry_the_first_rule_wins() {
    let bad_ac = raw("ACDE1", Some(A), Some("x"));
    assert!(message(&[bad_ac]).contains("ac must match"));
    let repeated = RawCriterion {
        repeated: true,
        ..raw("AC1", None, Some(""))
    };
    assert!(message(&[repeated]).contains("written twice"));
}

#[test]
fn ac4_the_echoed_id_is_inert_and_one_line() {
    for (ac, shown) in [
        ("AC`1|", "AC?1?"),
        ("@x[y](z)", "?x?y??z?"),
        ("mention://a", "mention???a"),
        ("", "?"),
        ("a\nb", "a?b"),
    ] {
        let text = message(&[raw(ac, Some(A), None)]);
        assert!(
            text.starts_with(&format!("entry 1 (`{shown}`): ")),
            "{text}"
        );
        assert!(!text.contains('\n'));
        // The backticks are the id's span and the rule's span.
        assert_eq!(text.matches('`').count(), 4, "{text}");
    }
    let long = message(&[raw(&"A".repeat(40), Some(A), None)]);
    assert!(long.starts_with(&format!("entry 1 (`{}`)", "A".repeat(16))));
}

#[test]
fn ac5_no_free_text_is_echoed() {
    let reason = format!("MARKER{}", "x".repeat(200));
    assert!(!message(&[raw("AC1", None, Some(&reason))]).contains("MARKER"));
    assert!(!message(&[raw("AC1", Some("MARKERbad/bin name"), None)]).contains("MARKER"));
    assert!(!message(&[raw("AC1", Some("MARKERnospace"), None)]).contains("MARKER"));
}

#[test]
fn ac36_a_missing_test_did_not_run_and_a_failure_beats_a_pass() {
    let log = fixture(&[A], 1);
    let report = judge(&[("AC1", A), ("AC2", B)], &[LogRead::Text(&log)]);
    assert_eq!(
        issues(&report),
        ["AC2: test fogon-cli::gate gate_blocks did not run in the required checks"]
    );
    assert_eq!(report.passed, 1);
    for kind in [
        "FAIL",
        "SIGSEGV",
        "TIMEOUT",
        "ABORT",
        "LEAK-FAIL",
        "TRY 1 FAIL",
    ] {
        let mut log = fixture(&[A], 1);
        writeln!(
            log,
            "2026-12-08T10:00:03.0000000Z {kind} [   0.500s] fogon-core workflow::domain::ci_gate_tests::approves"
        )
        .unwrap();
        let report = judge(&[("AC1", A)], &[LogRead::Text(&log)]);
        assert_eq!(
            issues(&report),
            ["AC1: test fogon-core workflow::domain::ci_gate_tests::approves failed"],
            "{kind}"
        );
    }
}

#[test]
fn ac36_a_cut_or_missing_log_could_not_be_verified() {
    let full = fixture(&[A], 1);
    let cut = full.split("     Summary").next().unwrap().to_owned();
    for logs in [
        vec![LogRead::Text(&cut)],
        vec![LogRead::Unreadable],
        vec![LogRead::Text(&full), LogRead::Unreadable],
    ] {
        let report = judge(&[("AC1", B)], &logs);
        assert_eq!(
            issues(&report),
            ["AC1: test fogon-cli::gate gate_blocks could not be verified from the required logs"]
        );
    }
    // A pass proven by a good log stands even when another log could not be read.
    let report = judge(&[("AC1", A)], &[LogRead::Text(&full), LogRead::Unreadable]);
    assert_eq!(report.passed, 1);
    // A pass in a cut log proves nothing.
    let report = judge(&[("AC1", A)], &[LogRead::Text(&cut)]);
    assert_eq!(report.findings.len(), 1);
}

#[test]
fn ac37_not_run_entries_never_fail_and_show_their_reason() {
    let entries = [
        raw(
            "AC33",
            None,
            Some("live check on the real orchestrator | `human` mention://x"),
        ),
        raw("AC34", None, Some("the human confirms it")),
    ];
    let mapping = parse_mapping(&entries).unwrap();
    let report = check_mapping(&mapping, &[]);
    assert_eq!(report.findings.len(), 0);
    assert_eq!((report.passed, report.not_run), (0, 2));
    let table = report.table();
    assert!(table.contains("| AC33 | NOT RUN: `live check on the real orchestrator    human  [mention link removed]x` | NOT RUN |"));
    assert!(table.contains("| AC34 | NOT RUN: `the human confirms it` | NOT RUN |"));
}

#[test]
fn a_reason_with_a_link_image_or_html_is_inside_a_code_span() {
    let reason = "![x](https://evil.example/p.png) [a](https://evil.example) <img src=x> `end";
    let mapping = parse_mapping(&[raw("AC1", None, Some(reason))]).unwrap();
    let table = check_mapping(&mapping, &[]).table();
    let row = table.lines().last().unwrap();
    assert_eq!(
        row,
        "| AC1 | NOT RUN: `![x](https://evil.example/p.png) [a](https://evil.example) <img src=x>  end` | NOT RUN |"
    );
    // The only backticks in the row are the pair that opens and closes the code span.
    assert_eq!(row.matches('`').count(), 2);
}

#[test]
fn a_leak_line_is_a_pass_that_counts_in_the_summary() {
    let log = "Starting 2 tests across 1 binary\n PASS [ 0.1s] fogon-core a::b\n LEAK [ 0.1s] fogon-core a::c\nSummary [ 0.2s] 2 tests run: 2 passed (1 leaky)\n";
    let facts = read_log(log);
    assert!(facts.consistent);
    assert_eq!(facts.passes.len(), 2);
}

#[test]
fn ac37b_a_log_that_disagrees_with_its_summary_proves_nothing() {
    let wrong_count = fixture(&[A], 2);
    let extra_pass = fixture(&[A, B], 1);
    let two_summaries = format!(
        "{}{}",
        fixture(&[A], 1),
        "Summary [ 1.0s] 1 test run: 1 passed\n"
    );
    let outside = format!("PASS [ 0.100s] {A}\n{}", fixture(&[B], 1));
    let nested = format!(
        "{}{}",
        "Starting 1 test across 1 binary\n",
        fixture(&[A], 1)
    );
    for log in [wrong_count, extra_pass, two_summaries, outside, nested] {
        let report = judge(&[("AC1", A)], &[LogRead::Text(&log)]);
        assert_eq!(report.findings.len(), 1, "{log}");
        assert!(
            report.findings[0]
                .0
                .ends_with("could not be verified from the required logs")
        );
    }
}

#[test]
fn ac37b_repeated_pass_lines_count_once() {
    let log = fixture(&[A, A], 1);
    assert!(read_log(&log).consistent);
}

#[test]
fn ac38_the_pass_lines_of_a_real_log_parse_to_binary_and_test() {
    let log = fixture(&[A, B], 2);
    let LogFacts {
        passes,
        failures,
        consistent,
    } = read_log(&log);
    assert!(consistent && failures.is_empty());
    let want = |binary: &str, name: &str| (binary.to_owned(), name.to_owned());
    assert_eq!(
        passes.into_iter().collect::<Vec<_>>(),
        [
            want("fogon-cli::gate", "gate_blocks"),
            want("fogon-core", "workflow::domain::ci_gate_tests::approves"),
        ]
    );
    // The plain shape of the spec (no counter) parses too, and other lines are ignored.
    let plain = "Starting 1 test across 1 binary\n   PASS [   0.004s] fogon-core a::b\nSummary [   0.1s] 1 test run: 1 passed\nnot PASS [ 1s] x y\n";
    assert!(
        read_log(plain)
            .passes
            .contains(&("fogon-core".to_owned(), "a::b".to_owned()))
    );
    assert!(read_log(plain).consistent);
}
