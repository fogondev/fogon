# FOGO-90 QA report

- Head: d414e730ea74cd096ef46fa2deb6ae7d42d9b79e (pull request #107) · Base: develop 7568d2488b4acbc627b15b39a9d782a818283d9f
- Environment: macOS (Darwin 25.2.0), QA sandbox (local port binding off, D74), runner `fogon qa run`
- Budget: 0 exploratory scenarios (no listener available)

## Acceptance criteria

Live scenarios that need a listener cannot run in the QA sandbox (`fogond` and the emulator fail with
`Operation not permitted` on bind, on base and head alike; `pass-2-setup-mode`). The human decided (card
`q-fogo-90-qa-sandbox`, option A) that these are `PASS (CI)`, citing the tests. `crates/fogon-daemon/tests/api.rs`
spawns the built `fogond` and talks to it over TCP. All 8 required checks of PR #107 are green (`test` and
`coverage`, run 47981546434); the human also reran `cargo nextest run -p fogon-daemon --features test-credential-store --test api` at d414e73: 30/30.

| AC | Result | Evidence |
| --- | --- | --- |
| 21 | PASS (CI) | `events_tests.rs`: `ac21_equal_snapshots_give_no_events`, `ac21_a_new_issue_is_added_and_a_status_change_names_both_statuses`, `ac21_a_run_starts_then_finishes_across_two_snapshots`, `ac21_the_events_come_in_the_documented_order`, `ac21_issues_of_unknown_projects_are_left_out` |
| 21b | PASS (CI) | `ac21b_the_kitchen_state_follows_the_board` |
| 21c | PASS (CI) | fogon-sqlite `ac21c_the_board_read_has_each_runs_id_role_and_saturating_token_sums`, `ac21c_sums_that_overflow_u64_saturate_and_the_read_succeeds` |
| 22 | PASS (CI) | `ac22_ac23_ac26_the_stream_follows_the_board_and_resumes_exactly` |
| 23 | PASS (CI) | same test; window edges in `events.rs` `ac23_the_window_edges_and_bad_ids` |
| 24 | PASS (CI) | `events.rs` `ac24_a_receiver_that_lags_past_256_events_is_told_so`, `ids_start_at_one_and_the_ring_keeps_the_last_1024` |
| 25 | PASS (CI) | `ac25_the_collector_events_come_once_per_streak_and_carry_no_secret`, `ac25_an_idle_stream_gets_a_keep_alive_and_setup_mode_still_streams` |
| 25b | PASS (CI) | `ac25b_sigterm_ends_open_streams_and_the_daemon_exits_in_time` |
| 25c | PASS (CI) | `ac25c_a_33rd_stream_is_refused_until_one_closes` |
| 26 | PASS (CI) | `ac22_ac23_ac26_...` (state equals kitchen events); setup mode in the `ac25_an_idle_stream...` test (`/v1/kitchen/state` at api.rs:1612) |
| 26b | PASS (CI) | `the_routes_of_part_c3_are_the_contracts`; `check_payload` on every frame (api.rs:1313, 1371) |

No criterion is `FAIL`; none is `NOT RUN`.

## Before and after

Live (no listener needed), `pass-2-setup-mode`: `--poll-interval 4` exit 2, bad `--allow-origin` exit 2, `--version`
exit 0 on both base and head: no difference. The SIGINT step failed on both for the sandbox reason above.

## Reproduced bugs

None named in the issue or in earlier verdicts.

## Exploratory

Not run: no listener (wrong input over HTTP, Ctrl-C at a prompt, a second run, two runtimes).

## Repository hygiene

None. The pull request adds no generated or binary artifact and does not touch `qa/scenarios/**` or `qa/seeds/**`.
Added files: the spec, `FOGO-90-design.md`, `FOGO-90-integration.md`, `events.rs`, `sse.rs`, `events_tests.rs`.

## Findings

None.
