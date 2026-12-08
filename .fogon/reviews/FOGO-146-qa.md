# FOGO-146 QA report

- Head: 4fcd4123df136fe797af6281633374eaa0afe926 (pull request #118; code identical to 812b105, the head only adds the DevOps report) · Base: develop 0d51975c0507648b68e10d3ef50973c3c888667e
- Environment: macOS (Darwin 25.2.0), agents' user, runner not invoked (see below)
- Budget: 0 exploratory scenarios (library change, no CLI command touched)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 23 | PASS (CI) | tests `nextest_output_yields_the_fail_line_with_the_line_before_and_the_panic_line`, `every_failure_pattern_matches`, `a_failing_actions_check_quotes_its_ids_annotations_and_log_lines`, `annotations_are_read_with_the_contract_path_and_only_their_four_fields`; check `test`, run 48088249048 (812b105, success). Run 48089284031 (head) still pending when read. Code read: ids come from the `where` of A1, patterns match the spec. |
| 24 | PASS (CI) | `sanitizing_removes_escapes_controls_stamps_and_mentions`, `lines_are_cut_at_300_characters`, `an_excerpt_has_at_most_20_lines_and_4_kib`, `a_run_of_seven_backticks_is_fenced_with_eight`, `only_five_failing_checks_in_name_order_get_an_excerpt`; same runs. Code read: control characters are filtered before the `mention://` replacement, so a control character cannot split it. |
| 25 | PASS (CI) | `an_expired_log_says_so_and_keeps_the_check_and_run`, `a_job_log_is_read_cut_at_4_mib_and_a_404_means_not_available`; `MAX_COMMENT_BYTES` 64 KiB cap in `verdict.rs`; 5 x 4 KiB excerpts fit. |
| Security | PASS | Excerpt text is only fenced and capped, never executed; gh path vectors match `github.yaml` (`listCheckRunAnnotations`, `getJobLogs`); the YAML header is untouched. |

Other checks: architecture, deny, gitleaks, lint, semgrep, trivy pass on the head. `test` and `coverage` were still running on the head when read (the same code passed in run 48088249048).

## Before and after
No `fogon` command or committed scenario of `qa/scenarios/` is touched (the change is library code reached through the CI gate hook, which no committed scenario covers). No runner scenario applied. The pull request does not change `qa/scenarios/**` or `qa/seeds/**`.

## Reproduced bugs
None named.

## Exploratory
None run; the budget was not used. Not tried: an end-to-end `fogon gate integration` run with a `gh` stand-in returning a real nextest log (no scenario in the library for it).

## Repository hygiene
Added files: `.fogon/reviews/FOGO-146-integration.md`, `excerpt.rs`, `excerpt_tests.rs`. No generated or binary artifacts.

## Findings
### F1 (minor): annotations can crowd out the log lines
The 20-line cap is shared by annotations and log lines (as the spec words it), so a check with 20 or more warning annotations shows no `FAIL` or `panicked at` line. Consider reserving lines for the log.
### F2 (minor): a 64 KiB cut may leave a fence open
`verdict.rs` truncates the whole comment at 64 KiB; with the 5 x 4 KiB cap it cannot happen in practice.
