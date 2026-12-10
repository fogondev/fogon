//! The card of an experiment: its rule block, each kind of check and the verdict.

use super::compare_tests::{graded, rubric};
use super::*;

/// A card with `block` as the body of its rule block.
fn card(block: &str) -> String {
    format!(
        "# E-009: a test card\n\n- **Status:** proposed\n- **Decision:** kept with an exception\n  (D90)\n- **Toggle:** x\n\n\
         ## Change\n\nOne sentence\nover two lines.\n\nMore.\n\n\
         ## Hypothesis\n\n\"With this, X goes down.\"\n\nExtra.\n\n\
         ## Decision rule\n\nKept when it improves.\n\n```yaml\n{block}\n```\n\n## Result\n\nnone\n"
    )
}

const RULE: &str = "fogon: experiment-rule\n\
    main: {metric: failures, criterion: header-valid, fewer: true, p_below: 0.05, label: invalid headers}\n\
    guards:\n\
    \x20 - {metric: passes, not: lower, scope: each_case}\n\
    \x20 - {metric: tokens, at_most: 10}";

fn parse(block: &str) -> Result<Rule, String> {
    Card::parse(&card(block)).and_then(|c| c.rule.ok_or_else(|| "no rule".to_owned()))
}

/// Eight runs per side of one case: the baseline fails `header-valid` in `base_fail` runs and the
/// candidate in `cand_fail`; a run that fails the header fails the case. Tokens are per side.
fn comparison(base_fail: usize, cand_fail: usize, tokens: (u64, u64)) -> Comparison {
    let side = |fails: usize, tokens: u64| -> Vec<Graded> {
        (0..8)
            .map(|i| {
                let failed: &[&str] = if i < fails { &["header-valid"] } else { &[] };
                graded("qa", i >= fails, (tokens, 1, 1), failed)
            })
            .collect()
    };
    compare(
        &side(base_fail, tokens.0),
        &side(cand_fail, tokens.1),
        &rubric(),
    )
    .unwrap()
}

#[test]
fn a_card_gives_its_title_change_hypothesis_decision_and_rule() {
    let parsed = Card::parse(&card(RULE)).unwrap();
    assert_eq!(parsed.title, "E-009: a test card");
    assert_eq!(parsed.change, "One sentence over two lines.");
    assert_eq!(parsed.hypothesis, "With this, X goes down.");
    assert_eq!(
        parsed.decision.as_deref(),
        Some("kept with an exception (D90)")
    );
    assert!(parsed.rule.is_some());
}

#[test]
fn a_card_without_a_rule_block_parses_with_no_rule() {
    let text = "# E-1: x\n\n## Decision rule\n\nKept when better.\n\n```sh\nmake x\n```\n";
    let parsed = Card::parse(text).unwrap();
    assert_eq!(parsed.rule, None);
    assert_eq!(parsed.decision, None);
}

#[test]
fn a_yaml_block_without_the_marker_is_not_a_rule() {
    assert_eq!(Card::parse(&card("other: 1")).unwrap().rule, None);
}

#[test]
fn malformed_and_unknown_rules_name_the_field() {
    for (block, expected) in [
        ("fogon: experiment-rule", "field `main` is missing"),
        (
            "fogon: experiment-rule\nmain: {metric: speed, at_most: 1}",
            "field `main.metric` is unknown: `speed`",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: tokens, at_most: 1, bogus: 2}",
            "field `main.bogus` is unknown",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: tokens, at_most: ten}",
            "field `main.at_most` is not a number: `ten`",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: tokens, at_most: 1}\nguards:\n  - {metric: pass_rate, not: higher}",
            "field `guards[0].not` is `higher`",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: tokens}",
            "field `main` needs exactly one of",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: failures, fewer: true}",
            "field `main.criterion` is missing",
        ),
        (
            "fogon: experiment-rule\nmain: metric tokens",
            "field `main` is not a `{key: value, ...}` mapping",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: pass_rate, not: worse, scope: each_case}",
            "field `main.scope`",
        ),
        (
            "fogon: experiment-rule\nmain: {metric: tokens, at_most: 1}\nsurprise: 1",
            "unexpected line `surprise: 1`",
        ),
    ] {
        let error = parse(block).unwrap_err();
        assert!(error.contains(expected), "{block}: {error}");
    }
}

#[test]
fn the_main_metric_passes_only_with_fewer_failures_and_a_small_p() {
    let rule = parse(RULE).unwrap();
    let verdict = rule.evaluate(&comparison(6, 0, (100, 100)));
    let main = &verdict.lines[0];
    assert!(main.passed && main.main, "{main:?}");
    assert_eq!(main.label, "invalid headers");
    assert_eq!(main.observed, "6/8 -> 0/8");
    assert_eq!(main.needed, "fewer, p < 0.05");
    assert_eq!(main.note, "(p = 0.007)");
    // 4 of 8 -> 0 of 8 is fewer but p = 0.077
    assert!(!rule.evaluate(&comparison(4, 0, (100, 100))).lines[0].passed);
    // equal and more failures are not fewer
    assert!(!rule.evaluate(&comparison(3, 3, (100, 100))).lines[0].passed);
    assert!(!rule.evaluate(&comparison(0, 6, (100, 100))).lines[0].passed);
}

#[test]
fn a_token_rise_over_the_limit_fails_its_guard_and_keeps_the_baseline() {
    let rule = parse(RULE).unwrap();
    let verdict = rule.evaluate(&comparison(6, 0, (100, 121)));
    assert!(verdict.lines[0].passed && verdict.lines[1].passed);
    let tokens = &verdict.lines[2];
    assert!(!tokens.passed && !tokens.main);
    assert_eq!(tokens.observed, "+21.0%");
    assert_eq!(tokens.needed, "at most +10.0%");
    assert!(!verdict.keep_candidate);
    assert_eq!(
        verdict.conclusion(),
        "one guard failed, so the rule keeps the baseline"
    );
}

#[test]
fn every_check_holding_keeps_the_candidate() {
    let rule = parse(RULE).unwrap();
    let verdict = rule.evaluate(&comparison(6, 0, (100, 110)));
    assert!(verdict.keep_candidate);
    assert!(verdict.lines.iter().all(|l| l.passed));
    assert_eq!(
        verdict.conclusion(),
        "every check holds, so the rule keeps the candidate"
    );
}

#[test]
fn a_failed_main_metric_keeps_the_baseline() {
    let rule = parse(RULE).unwrap();
    let verdict = rule.evaluate(&comparison(3, 3, (100, 100)));
    assert!(!verdict.keep_candidate);
    assert_eq!(
        verdict.conclusion(),
        "the main metric failed, so the rule keeps the baseline"
    );
}

#[test]
fn a_case_that_passes_fewer_runs_fails_the_each_case_guard() {
    let rule = parse(RULE).unwrap();
    // the candidate fails more headers, so it passes fewer runs
    let verdict = rule.evaluate(&comparison(0, 4, (100, 100)));
    let guard = &verdict.lines[1];
    assert!(!guard.passed);
    assert_eq!(guard.observed, "qa 8/8 -> 4/8");
}

#[test]
fn interval_and_verdict_checks_on_tokens_need_enough_samples() {
    // one case is too thin for an interval; a tie holds the verdict guards
    let thin = comparison(0, 0, (100, 100));
    let rule = parse(
        "fogon: experiment-rule\nmain: {metric: tokens, interval_below: -10}\nguards:\n  - {metric: pass_rate, not: worse}\n  - {metric: time, not: higher}",
    )
    .unwrap();
    let verdict = rule.evaluate(&thin);
    assert!(!verdict.lines[0].passed);
    assert_eq!(verdict.lines[0].observed, "no interval (too few samples)");
    assert_eq!(verdict.lines[0].needed, "whole interval below -10.0%");
    assert!(verdict.lines[1].passed && verdict.lines[2].passed);
    assert!(verdict.lines[1].observed.starts_with("8/8 -> 8/8"));
    assert_eq!(verdict.lines[2].observed, "no interval (too few samples)");
    assert_eq!(verdict.lines[2].needed, "not higher");
}

#[test]
fn a_whole_interval_below_the_limit_passes() {
    let side = |tokens: u64| -> Vec<Graded> {
        (0..6)
            .map(|i| graded(&format!("c{}", i % 2), true, (tokens + i, 1, 1), &[]))
            .collect()
    };
    let result = compare(&side(1000), &side(500), &rubric()).unwrap();
    let rule =
        parse("fogon: experiment-rule\nmain: {metric: tokens, interval_below: -10}").unwrap();
    let line = &rule.evaluate(&result).lines[0];
    assert!(line.passed, "{line:?}");
    assert!(line.observed.starts_with("change [-"), "{line:?}");
}

#[test]
fn the_winner_of_a_case_is_the_significant_side_else_a_tie() {
    let better = comparison(6, 0, (100, 100));
    assert_eq!(winner(&better.cases[0]), Winner::Candidate);
    let worse = comparison(0, 6, (100, 100));
    assert_eq!(winner(&worse.cases[0]), Winner::Baseline);
    let tie = comparison(3, 2, (100, 100));
    assert_eq!(winner(&tie.cases[0]), Winner::Tie);
}

#[test]
fn a_case_summary_says_who_won_the_pass_counts_and_a_notable_token_change() {
    let better = comparison(6, 0, (100, 121));
    assert_eq!(
        case_summary(&better.cases[0]),
        "candidate better (pass 2/8 -> 8/8, p=0.007); tokens +21%"
    );
    let tie = comparison(3, 2, (100, 105));
    assert_eq!(
        case_summary(&tie.cases[0]),
        "tie (pass 5/8 -> 6/8, within noise)"
    );
    let same = comparison(2, 2, (100, 100));
    assert_eq!(case_summary(&same.cases[0]), "tie (pass 6/8 -> 6/8)");
}

#[test]
fn a_verdict_check_reads_the_interval_of_the_change() {
    let side = |tokens: u64| -> Vec<Graded> {
        (0..6)
            .map(|i| graded(&format!("c{}", i % 2), true, (tokens + i, 1, 1), &[]))
            .collect()
    };
    let result = compare(&side(1000), &side(500), &rubric()).unwrap();
    let rule = parse("fogon: experiment-rule\nmain: {metric: tokens, not: higher}").unwrap();
    let line = &rule.evaluate(&result).lines[0];
    assert!(line.passed, "{line:?}");
    assert!(line.observed.ends_with(": lower"), "{line:?}");
    let rule = parse("fogon: experiment-rule\nmain: {metric: tokens, not: lower}").unwrap();
    assert!(!rule.evaluate(&result).lines[0].passed);
}
