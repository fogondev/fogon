# FOGO-84 QA report (second pass, after the security review fix B-1)

- Head: 720118e45c6b42cc3ecd4e7f988f6c415be5421b (pull request #94; code head d7fd39d, the last commit only edits `.fogon/reviews/FOGO-84-integration.md`) · Base: develop d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c
- Environment: macOS (Darwin 25.2.0) arm64, the agents' user, runner `fogon` as installed (PRs #100, #101)
- Budget: 5 steps in one scenario file, head and base
- First pass (head 8d88f6c, approved) is in `FOGO-84-qa/pass-11-eval-run.evidence.md`. Changes since: `preflight.rs`, `preflight_tests.rs`, `domain/mod.rs`, `fogon-evals/src/container.rs` and its tests, `eval_setup.rs`, `evals/README.md` (B-1, N-B).

Decision in force (human, 2026-12-07 21:45): criteria that need an emulator or a pseudo-terminal are `PASS (CI)`. The sandbox denies `openpty`, so `tty: true` steps are not run.

## Acceptance criteria

CI: run 47930193343 and run 47930193298 on d7fd39d completed successfully (all 8 checks). On 720118e, run 47930810383 (gitleaks, semgrep, trivy) succeeded and lint, architecture and deny pass; `test` and `coverage` (run 47930810636) were still running, but 720118e differs from d7fd39d only in a review document.

| AC | Result | Evidence |
| --- | --- | --- |
| 34, 37, 55, 65, 67, 78, 79, 84.1–84.6 | PASS (CI) | unchanged from the first pass; the test names are in that report; run 47930193343 |
| 40 (agents' account refuses) | PASS | live on head: `eval-run-live/head/04-the-agents-account-is-refused-before-an.txt`, exit 2, no plan printed; markers themselves PASS (CI), `each_agent_marker_refuses_run_before_any_engine_call` |
| B-1 (preflight accepts only `MULTICA_CLI_PATH=/opt/fogon/stand-ins/multica`) | PASS (CI) | `the_stand_in_path_is_the_one_multica_variable_a_run_may_set` (stand-in value passes; other values, `MULTICA_TOKEN`, `MULTICA_SERVER_URL`, `MULTICA_CLI_PATH2` are findings) and `the_environment_of_a_run_passes_the_preflights_variable_rules` (`crates/fogon-evals/tests/container.rs`). Needs a container, so not runnable live |
| The human's real confirmation run | NOT RUN | E10: no agent performs a real run; for the human at ready_for_human. Note for the human: B-1 was exactly the kind of failure only a real run shows, so the confirmation run is the real test of the container turn |

## Before and after

`eval-run-live` on head and base: `--help` differs (base exit 2, no `eval run`; head exit 0 with the flags), which the spec asks for. Usage errors, `--repeat 0`, the agents'-account refusal and a second run of the same command (`--out work-out`) give the same exit 2 on both. No unrequested difference. Evidence: `eval-run-live/diff.txt`.

## Reproduced bugs

B-1 (from the CISO verdict): needs a container run, not reproducible here; covered by the CI tests above.

## Exploratory

Wrong input (no arguments, `--repeat 0`), second run of the same command, nonexistent packs. Not tried: terminal steps (`openpty` is denied), Ctrl-C at the prompt, unwritable `--out`, two runtimes.

## Repository hygiene

Files the pull request adds beyond the first pass: none. No generated or binary artifacts. No changes to `qa/scenarios/**` or `qa/seeds/**`.

## Findings

None.
