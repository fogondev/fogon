# FOGO-84 QA report (third pass, after the human's confirmation run)

- Head: 8b4cb616dc2d9bcacffe6e5f207354713b730ed3 (pull request #94; code head 7ffbe53, the last commit only edits `.fogon/reviews/FOGO-84-integration.md`) · Base: develop 992d4673a9ea95a75f3ce240b7885d8a385fc3b6
- Environment: macOS (Darwin 25.2.0) arm64, the agents' user, runner `fogon` as installed
- Budget: 5 steps in one scenario file, head and base
- Changes since the second pass (d7fd39d): a failed turn now records and prints why (`reason`: the last stream-json `result` line, or the last line; redacted before the 200-character cut); a run that exited badly with no tokens is "failed before the model answered", not a comparison; files `provider.rs`, `real.rs`, `run.rs`, `record.rs`, `redact.rs`, `runner.rs`, `eval_run.rs`, `evals/README.md` and their tests.

Decision in force (human): criteria needing an emulator, a terminal or a container are `PASS (CI)`; the sandbox denies `openpty`.

## Acceptance criteria

CI: runs 47951251274 and 47951251431 on 7ffbe53 completed successfully (all 8 checks). On 8b4cb61 the runs (47951925267, 47951925237) were still in progress; 8b4cb61 differs from 7ffbe53 only in a review document.

| AC | Result | Evidence |
| --- | --- | --- |
| 34, 37, 55, 65, 67, 78, 79, 84.1–84.6, B-1 | PASS (CI) | unchanged from earlier passes; tests as in the first and second reports; run 47951251274 |
| 40 (agents' account refuses) | PASS | live on head: `eval-run-live/head/04-the-agents-account-is-refused-before-an.txt`, exit 2, no plan printed |
| Confirmation-run defect 1: a failed turn shows why, token redacted | PASS (CI) | `a_failed_turn_says_why_from_the_result_line_with_the_token_redacted`, `a_failed_turn_without_a_result_line_gives_its_last_line_and_a_clean_one_gives_none`, `a_token_cut_by_the_length_bound_is_redacted_before_the_cut` (`real_tests.rs`), `a_result_line_says_how_the_turn_ended_and_other_lines_say_nothing` (`provider.rs`) |
| Confirmation-run defect 2: a run that never reached the model is not a comparison | PASS (CI) | `a_run_that_ended_badly_without_a_token_failed_before_the_model_answered` |
| The human's confirmation run on this head | NOT RUN | E10: no agent performs a real run. The previous real run failed (both turns exit 1, rejected token or similar); this pass cannot tell whether the cause was the token or the container, so the human's re-run is the real test, and the new `reason` line should now say why |

## Before and after

`eval-run-live` on head and base: `--help` differs (base exit 2, no `eval run`; head exit 0 with the flags), as the spec asks. Usage errors, `--repeat 0`, the agents'-account refusal and a second run give exit 2 on both. No unrequested difference. Evidence: `eval-run-live/diff.txt`.

## Reproduced bugs

The confirmation run's silent failure (exit 1, 0 tokens, no reason): needs a real token and a container, not reproducible in this sandbox; covered by the fake-engine tests above.

## Exploratory

Wrong input, a second run of the same command, nonexistent packs. Not tried: terminal steps (`openpty` denied), Ctrl-C at the prompt, unwritable `--out`, two runtimes.

## Repository hygiene

Files added beyond the earlier passes: none outside `.fogon/`. No generated or binary artifacts. No changes to `qa/scenarios/**` or `qa/seeds/**`.

## Findings

None.
