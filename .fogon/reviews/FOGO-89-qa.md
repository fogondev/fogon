# FOGO-89 QA report (pass 2, after the contract re-application)

- Head: ab57c04eec58c73360d313c63c1cf4d5b3d22355 (pull request #65; code identical to 5ad462a, since then only `.fogon/contracts/multica.yaml` 1.4.0, `multica-emulator.yaml` 1.3.0 and review reports changed; no file under `crates/` or `qa/`) · Base: develop 417c08b (develop is now d2bc4be; the pull request is MERGEABLE)
- Environment: macOS (Darwin 25.2.0) arm64, the agents' user, installed runner `fogon qa run`
- Budget: no exploratory beyond usage/refusal checks, about 10 min
- Decision applied (Andrew, option A): emulator-dependent criteria are `PASS (CI)`; the rest runs live. The sandbox cannot open local ports, so the daemon was not run live.

## Acceptance criteria

CI on the head ab57c04 (docs-only commit) is still running; the code-bearing head cdf910a had all 8 required checks green per DevOps, and the earlier head 5ad462a was green in run 47914665220 / 47914665228. Nothing under `crates/` changed after 5ad462a.

| AC | Result | Evidence |
| --- | --- | --- |
| 16 | PASS (CI) | `fogon-daemon/tests/api.rs::ac16_ac20_the_service_board_matches_the_seeded_timeline`, `collect_tests.rs::ac16_the_service_board_is_built_from_the_collected_state`, run 47914665220 |
| 17 | PASS (CI) | `board_tests.rs::ac17_the_station_rule_gives_each_state_and_the_first_match_wins`, run 47914665220 |
| 18 | PASS (CI) | `fogon-sqlite/tests/metrics.rs::ac18_a_second_process_writing_waits_for_the_lock_instead_of_failing`, run 47914665220 |
| 19 | PASS (CI) | `api.rs::ac19_the_collector_reports_a_failure_keeps_the_data_and_recovers`, run 47914665220 |
| 20 | PASS (CI) | `metrics.rs::ac20_titles_and_creation_times_are_kept_and_old_rows_read_as_unknown`, `board_tests.rs::titles_are_escaped_one_line_and_cut_by_characters`, run 47914665220 |
| 20b | Withdrawn (D60) | not checked |

## Previous finding

F1 (contract bump missing) is closed: `multica.yaml` is 1.4.0 and mentions `created_at` (13 places), `multica-emulator.yaml` is 1.3.0, text-only commit approved by the CISO; it matches `IssueTitle::new` and `fogon-multica/src/usage.rs` per the CISO.

## Before and after

`pass-6-live` (head ab57c04 against base 417c08b): `fogon stats` help, unknown flag, missing config, bad date, and `fogond` help and unknown option: all pass on both, no difference. Emulator scenarios: not run live (accepted through CI).

## Reproduced bugs, exploratory

None named. Not tried: anything needing the daemon port or emulator.

## Repository hygiene

The pull request adds only source, tests and review reports (the review attachment `.fogon/reviews/FOGO-89-qa/pass-5-live.evidence.md` is a reviewer file). No generated or binary artifacts, nothing under `qa/`.

## Findings

DevOps F3 (non-blocking): the `test` check failed once on `7435301` and passed on the next head with identical code. Flaky test, unidentified; someone with CI log access should name it and fix it in its own issue. I do not treat it as blocking for this change.
