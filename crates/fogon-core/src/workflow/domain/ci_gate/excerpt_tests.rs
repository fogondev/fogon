use super::*;

fn annotation(level: &str, message: &str) -> Annotation {
    Annotation {
        level: level.into(),
        path: Some("src/a.rs".into()),
        start_line: Some(3),
        message: message.into(),
    }
}

#[test]
fn nextest_output_yields_the_fail_line_with_the_line_before_and_the_panic_line() {
    let log = "2026-12-08T10:00:00.5Z starting\n\
2026-12-08T10:00:01Z   FAIL [   0.1s] core a::b\n\
2026-12-08T10:00:02Z thread 'a::b' panicked at src/x.rs:1:1:\n\
2026-12-08T10:00:03Z quiet line\n";
    let out = excerpt(&[], JobLog::Text(log)).unwrap();
    assert_eq!(
        out,
        "```text\nstarting\n  FAIL [   0.1s] core a::b\nthread 'a::b' panicked at src/x.rs:1:1:\n```\n"
    );
}

#[test]
fn every_failure_pattern_matches() {
    for line in [
        "FAIL [ 1s] c t",
        "x panicked at y",
        "error: could not compile",
        "error[E0308]: mismatched",
        "test result: FAILED. 1 passed",
        "assertion `left == right` failed",
        "##[error]Process completed with exit code 101.",
    ] {
        let found = excerpt(&[], JobLog::Text(&format!("ok\n{line}\nok"))).unwrap();
        assert!(found.contains(line), "{line}");
    }
    assert_eq!(excerpt(&[], JobLog::Text("all good\nerror-free")), None);
}

#[test]
fn sanitizing_removes_escapes_controls_stamps_and_mentions() {
    let line =
        clean_line("2026-12-08T10:00:00.1Z \x1b[1;31mred\x1b[0m\x07 a\tb \x00MENTION://agent/1");
    assert_eq!(line, "red a\tb [mention link removed]agent/1");
    // Stripping a control character cannot assemble a mention.
    assert_eq!(clean_line("men\x00tion://x"), "[mention link removed]x");
}

#[test]
fn lines_are_cut_at_300_characters() {
    assert_eq!(clean_line(&"é".repeat(400)).chars().count(), 300);
}

#[test]
fn an_excerpt_has_at_most_20_lines_and_4_kib() {
    let many = "error: again\n".repeat(100);
    let out = excerpt(&[], JobLog::Text(&many)).unwrap();
    assert_eq!(out.lines().count(), 22);
    let wide = format!("error: {}\n", "x".repeat(290)).repeat(30);
    let out = excerpt(&[], JobLog::Text(&wide)).unwrap();
    assert!(out.len() <= 4 * 1024 + 20, "{}", out.len());
}

#[test]
fn a_run_of_seven_backticks_is_fenced_with_eight() {
    let out = excerpt(&[annotation("failure", "a ```````b")], JobLog::Skipped).unwrap();
    assert!(
        out.starts_with("````````text\n") && out.ends_with("\n````````\n"),
        "{out}"
    );
    assert!(fenced("plain").starts_with("```text\n"));
}

#[test]
fn only_failure_and_warning_annotations_count() {
    let notes = [annotation("notice", "n"), annotation("warning", "w")];
    let out = excerpt(&notes, JobLog::Skipped).unwrap();
    assert!(out.contains("src/a.rs:3: w") && !out.contains("src/a.rs:3: n"));
    assert_eq!(excerpt(&[annotation("notice", "n")], JobLog::Skipped), None);
}

#[test]
fn expired_logs_say_so() {
    assert_eq!(
        excerpt(&[], JobLog::Gone).as_deref(),
        Some("logs not available\n")
    );
}
