# FOGO-89 QA report

- Head: 5ad462a7ec7efddccc7a2f3275538940536d7681 (pull request #65) · Base: develop 417c08b949e16d7570566115af3a808397a9e014 (develop has since moved to d2bc4be; the pull request merges cleanly: MERGEABLE)
- Environment: macOS 26 (Darwin 25.2.0) arm64, the agents' user, runner installed at /usr/local/bin/fogon (PR #100/#101)
- Budget: 0 exploratory scenarios beyond the usage/refusal ones below, about 15 min
- Decision applied (Andrew, option A): scenarios that need the Multica emulator are accepted as `PASS (CI)`; everything else ran live. The sandbox cannot listen on local ports, so the daemon itself (`fogond` serving `/v1/service`) could not be started live.

## Acceptance criteria

CI: all 8 required checks pass on the head, run 47914665220 (architecture, coverage, deny, lint, test) and 47914665228 (gitleaks, semgrep, trivy), from `gh pr checks 65`.

| AC | Result | Evidence |
| --- | --- | --- |
| 16 | PASS (CI) | `test`/`coverage`, run 47914665220: `fogon-daemon/tests/api.rs::ac16_ac20_the_service_board_matches_the_seeded_timeline`, `collect_tests.rs::ac16_the_service_board_is_built_from_the_collected_state` |
| 17 | PASS (CI) | `board_tests.rs::ac17_the_station_rule_gives_each_state_and_the_first_match_wins`, run 47914665220 |
| 18 | PASS (CI) | `fogon-sqlite/tests/metrics.rs::ac18_a_second_process_writing_waits_for_the_lock_instead_of_failing`, run 47914665220. Live: `fogon stats --help` still lists `--no-collect` on head (`pass-5-live/stats-without-an-emulator/head/01-stats-help.txt`) |
| 19 | PASS (CI) | `fogon-daemon/tests/api.rs::ac19_the_collector_reports_a_failure_keeps_the_data_and_recovers`, run 47914665220 (needs the emulator going down and up) |
| 20 | PASS (CI) | `fogon-sqlite/tests/metrics.rs::ac20_titles_and_creation_times_are_kept_and_old_rows_read_as_unknown`, `board_tests.rs::titles_are_escaped_one_line_and_cut_by_characters`, `api.rs::ac16_ac20...`, run 47914665220 |
| 20b | Withdrawn (D60) | not checked |

## Before and after

Scenarios run on base and head (`pass-5-live`, bundle `pass-5-live.evidence.md`):

- `stats-without-an-emulator`: help, unknown flag (exit 2), missing config (exit 2), bad date (exit 2): no difference between base and head.
- `fogond-usage`: `fogond --help` (exit 0) and `fogond --bogus` (exit 2): no difference.
- Live scenarios against the emulator (`stats.yaml`: collect, second run on the same state, `--no-collect`) NOT RUN live: the sandbox forbids the emulator's local port. The migration and second-run behavior are covered by CI (`fogon-sqlite` migrations tests and `fogon-cli/tests/stats.rs`, run 47914665220).
- Regression library (`qa/scenarios/**`): the pull request changes none of it. The commands it touches (`fogon stats`, daemon) are not covered by committed scenarios; the committed ones all need the emulator (doctor, init, login), so they are accepted through CI as well.

## Reproduced bugs

None named in the issue or earlier QA verdicts. (An earlier rejection was an integration CI wall-clock test, fixed in 93048f3; CI is green.)

## Exploratory

Wrong input (unknown flag, bad date, missing config) for `fogon stats` and `fogond`: clean usage errors, same on base and head. Not tried: Ctrl-C, file permissions of the state, two daemons, collector with a down emulator live (all need the daemon port or the emulator; CI covers AC19).

## Repository hygiene

Added files: `.fogon/reviews/FOGO-89-{design,integration,security}.md`, `crates/fogon-core/src/metrics/application/service.rs`, `crates/fogon-core/src/metrics/domain/board.rs`, `board_tests.rs`, `crates/fogon-daemon/src/engine.rs`. No generated or binary artifacts. Nothing under `qa/`.

## Findings

### F1 (minor, from DevOps F2): the multica contract bump is not on the branch
`.fogon/contracts/multica.yaml` is still 1.3.0 and says titles are ignored (line 584: "titles, descriptions, metadata ... are ignored"), and `multica-emulator.yaml` has no `title`/`created_at`, while the code reads and keeps both (spec "Issue titles"). The emulator seed validation in code already accepts them. The code and its tests are correct; only the contract text lags. The Developer cannot edit contracts, so rejecting to `in_dev` would not fix it. The Architect must re-apply it (multica 1.4.0, emulator 1.3.0, text in commit 84a95dd) before the pull request is merged: the Chief of Staff should confirm that before the human merges.

### Not tested live
The daemon HTTP behavior (`GET /v1/service`, the collector loop) was not run live, only through CI, by decision.
