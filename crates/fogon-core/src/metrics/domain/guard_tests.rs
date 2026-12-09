//! The guard's refusals in a run's messages, on real shapes.

use super::*;

const REAL: &str = "PreToolUse:Bash hook error: [/opt/fogon/bin/fogon guard --policy /home/agent/.fogon/roles/chief-of-staff/policy.json]: fogon policy (chief-of-staff): chief-of-staff has not posted a handoff for todo -> spec_ready in this visit of todo";

fn run() -> RemoteId {
    RemoteId::new("run-1").expect("id")
}

fn entry<'a>(
    seq: u64,
    kind: &'a str,
    tool: Option<&'a str>,
    output: Option<&'a str>,
) -> MessageEntry<'a> {
    MessageEntry {
        seq,
        kind,
        tool,
        output,
    }
}

#[test]
fn the_real_refusal_gives_role_reason_and_rule() {
    let refusal = read_guard_refusal(7, Some("Bash"), REAL).expect("a refusal");
    assert_eq!(refusal.seq, 7);
    assert_eq!(refusal.tool.as_deref(), Some("Bash"));
    assert_eq!(refusal.role, "chief-of-staff");
    assert_eq!(
        refusal.reason,
        "chief-of-staff has not posted a handoff for todo -> spec_ready in this visit of todo"
    );
    assert_eq!(
        refusal.rule,
        "<role> has not posted a handoff for <status> -> <status> in this visit of <status>"
    );
}

#[test]
fn a_json_quoted_output_loses_one_leading_quote_and_the_escaped_rest_of_the_line() {
    let quoted = format!("\"{REAL}\\nsecond line with a token\"");
    let refusal = read_guard_refusal(1, None, &quoted).expect("a refusal");
    assert_eq!(
        refusal.reason,
        "chief-of-staff has not posted a handoff for todo -> spec_ready in this visit of todo"
    );
    assert_eq!(
        refusal.tool.as_deref(),
        Some("Bash"),
        "the tool of the prefix when the message has none"
    );
}

#[test]
fn only_the_first_line_of_the_reason_is_kept() {
    let output = format!("{REAL}\nsecret=mul_s3cr3t_t0k3n");
    let refusal = read_guard_refusal(1, Some("Bash"), &output).expect("a refusal");
    assert!(!refusal.reason.contains("mul_s3cr3t"));
    assert!(!refusal.rule.contains("mul_s3cr3t"));
}

#[test]
fn an_output_that_is_not_the_guards_is_not_a_refusal() {
    for output in [
        "total 0\ndrwxr-xr-x  token mul_s3cr3t_t0k3n",
        "fogon policy (developer): looks like one but does not start with PreToolUse:",
        "PreToolUse:Bash hook error: [x]: some other hook said no",
        "PreToolUse:Bash hook error: fogon policy (Dev Eloper): nope",
        "PreToolUse:Bash hook error: fogon policy (developer) nope",
        "  PreToolUse:Bash hook error: fogon policy (developer): leading spaces",
        "",
    ] {
        assert_eq!(
            read_guard_refusal(1, Some("Bash"), output),
            None,
            "{output:?}"
        );
    }
}

#[test]
fn the_reason_is_cut_to_200_characters_and_only_printable_ascii_is_kept() {
    let long = "x".repeat(300);
    let output = format!("PreToolUse:Bash hook error: fogon policy (developer): {long}");
    let refusal = read_guard_refusal(1, None, &output).expect("a refusal");
    assert_eq!(refusal.reason.chars().count(), MAX_REASON);

    let odd =
        "PreToolUse:Bash hook error: fogon policy (developer): x\u{e9}y\u{1b}[2J\ttab \u{1f600}";
    let refusal = read_guard_refusal(1, None, odd).expect("a refusal");
    assert_eq!(refusal.reason, "x?y?[2J?tab ?");
    assert!(refusal.reason.bytes().all(|b| (0x20..0x7f).contains(&b)));
}

#[test]
fn the_rule_replaces_issue_keys_statuses_roles_and_numbers() {
    assert_eq!(
        normalize_rule("FOGO-190 moved by developer to in_dev after 3 tries, QA2-7 too, in todo"),
        "<issue> moved by <role> to <status> after <n> tries, <issue> too, in <status>"
    );
    // Two issues of the same rule group together.
    assert_eq!(
        normalize_rule(
            "developer has not posted a handoff for in_dev -> integration in this visit of in_dev"
        ),
        normalize_rule(
            "qa has not posted a handoff for security_review -> done in this visit of security_review"
        ),
    );
    assert_eq!(normalize_rule("a plain reason"), "a plain reason");
}

#[test]
fn counts_tool_calls_and_text_messages_and_keeps_only_the_refusals() {
    let secret = "AWS_SECRET=mul_s3cr3t_t0k3n";
    let entries = [
        entry(1, "text", None, None),
        entry(2, "tool_use", Some("Bash"), None),
        entry(3, "tool_result", Some("Bash"), Some(secret)),
        entry(4, "thinking", None, None),
        entry(5, "tool_use", Some("Bash"), None),
        entry(6, "tool_result", None, Some(REAL)),
        entry(6, "tool_result", None, Some(REAL)),
        entry(7, "text", None, None),
    ];
    let messages = RunMessages::summarize(run(), entries);
    assert!(messages.readable);
    assert_eq!(messages.tool_calls, 2);
    assert_eq!(messages.text_messages, 2);
    assert_eq!(messages.refusals.len(), 1);
    assert_eq!(messages.refusals[0].seq, 6);
    assert!(
        !format!("{messages:?}").contains("mul_s3cr3t"),
        "no other output is kept"
    );
}

#[test]
fn a_run_with_no_messages_is_readable_with_zero_counts() {
    let messages = RunMessages::summarize(run(), []);
    assert!(messages.readable);
    assert_eq!((messages.tool_calls, messages.text_messages), (0, 0));
    assert!(!RunMessages::unreadable(run()).readable);
}
