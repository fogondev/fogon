# FOGO-84 QA report

- Head: 8d88f6ce788e9c2b8c7a117f208169ff0b090988 (pull request #94) · Base: develop 1b12f1acc89056569dcd4ba1946f37e4940ad9d1
- Environment: macOS (Darwin 25.2.0) arm64, the agents' user, runner `fogon` as installed at `/usr/local/bin/fogon` (PRs #100 and #101)
- Budget: 6 exploratory steps in 2 scenario files (head and base), well under 10 scenarios / 45 min

Human decision (comment of 2026-12-07 21:45): the runner cannot start emulators in this sandbox, so criteria that need an emulator or a pseudo-terminal are `PASS (CI)`, citing the green run. The sandbox also denies `openpty` (`script: openpty: Operation not permitted`), so every `tty: true` step fails here on head and base alike; that is the environment, not the code.

## Acceptance criteria

CI for head 8d88f6c: run 47908974803 (`test`, `coverage`, `lint`, `architecture`, `deny`) and run 47908974739 (`gitleaks`, `semgrep`, `trivy`): all 8 checks pass.

| AC | Result | Evidence |
| --- | --- | --- |
| 34 (confirmation read from /dev/tty, refused without a terminal) | PASS (CI) | `without_a_terminal_it_refuses_and_runs_nothing`, `only_yes_runs_and_every_other_answer_runs_nothing` in `crates/fogon-cli/tests/eval_run.rs`, `test` run 47908974803. Live: the non-terminal refusal could not be reached (the agents' account refuses first, see AC 40) |
| 37 (CLI part, token only from the keychain) | PASS (CI) | `the_docker_argv_and_environment_are_exactly_the_allow_lists`, `a_run_that_does_not_complete_exits_1_and_the_records_hold_no_token`, `test` |
| 40 (agent markers / agents' account refuse) | PASS (CI) + live | CI: `each_agent_marker_refuses_run_before_any_engine_call`. Live on head: `eval-run-refusals/head/04-nonexistent-packs-no-terminal.txt`: exit 2, `error: real runs cannot start as the agents' account (fogon)`, nothing else checked. The runner refuses scenario env markers (`CLAUDECODE`), so the markers themselves are CI only |
| 41 | PASS (CI) | preflight tests in `fogon-core` (`preflight_tests.rs`), `test` |
| 55 (`MIN_EVAL_CLI_VERSION`) | PASS (CI) | `an_old_or_unreadable_claude_code_version_refuses_before_the_plan`, `container_tests.rs` |
| 65 (missing image / token refuses before the plan) | PASS (CI) | `a_missing_image_or_token_refuses_before_the_plan` |
| 67 (docker argv and client environment allow-list) | PASS (CI) | `the_docker_argv_and_environment_are_exactly_the_allow_lists` |
| 78 (leftover containers listed; SIGINT/SIGTERM) | PASS (CI) | `a_leftover_container_is_listed_and_never_killed`, `sigint_sigterm_and_sighup_stop_the_running_container_and_start_nothing_more`, core `real_tests.rs`; the pty signal test passed in CI (DevOps note) |
| 79 (run id) | PASS (CI) | `run_id` unit test, `another_invocation_has_other_container_names_and_leaves_no_run_roots` |
| 84.1 (run roots under `$HOME/.fogon/eval-runs`, removed without `--keep`) | PASS (CI) | same two tests as AC 67 / 79 |
| 84.2 (used `--out`, unreadable `--reuse` exit 2) | PASS (CI) | `a_used_out_directory_and_an_unreadable_reuse_record_are_refused` |
| 84.3 (scores and summary lines) | PASS (CI) | `a_run_that_does_not_complete_exits_1_and_the_records_hold_no_token` and the fake-engine tests |
| 84.4 (`wrong_mount` for tmpfs under `/proc` and `/dev`) | PASS (CI) | `crates/fogon-core/src/evals/domain/preflight_tests.rs` |
| 84.5 (`image_info`) | PASS (CI) | `crates/fogon-docker/tests/image_info.rs` |
| 84.6 (container-turn install, probe, pass-through) | PASS (CI) | `crates/fogon-claude-code/tests/provider.rs`, `container_turn_passes_its_arguments_through` |
| The human's real confirmation run | NOT RUN | E10: no agent performs a real run; for the human at ready_for_human |

## Before and after

Scenario `eval-run-refusals` ran on head and base:
- `--help`: base exit 2 (no `eval run` subcommand), head exit 0 listing `--baseline`, `--candidate`, `--keep`, `--repeat`. The spec asks for this.
- Missing arguments: exit 2 on both. `--repeat 0`: exit 2 on both. Nonexistent packs, no terminal: exit 2 on both (head: the agents'-account refusal; base: usage error). The spec asks for the new command, so no unrequested difference.
- `eval-run-second-run` (two identical invocations in a terminal): not executable here, see below. `diff.txt` is empty.

## Reproduced bugs

None named in the issue or in earlier verdicts.

## Exploratory

Tried: no arguments, `--repeat 0`, nonexistent packs without a terminal, `--help`.
Not run, and why: the three `tty: true` steps (nonexistent packs in a terminal, a first and a second run of the same command with an existing `--out`) fail on head and base with `script: openpty: Operation not permitted`, so they say nothing about the change. Not tried: Ctrl-C at the confirmation prompt, unwritable `--out`, two runtimes (all need a pty or a container engine; the pty cases are covered by the CI tests above).

## Repository hygiene

Files the pull request adds: `.fogon/reviews/FOGO-84-design.md`, `.fogon/reviews/FOGO-84-integration.md`, `.fogon/specs/FOGO-84.md`, `crates/fogon-claude-code/src/container_install.rs`, `crates/fogon-cli/src/eval_run.rs`, `crates/fogon-cli/tests/eval_run.rs`, `crates/fogon-docker/tests/image_info.rs`. No generated or binary artifacts. Changes to `qa/scenarios/**` or `qa/seeds/**`: none.

## Findings

None.
