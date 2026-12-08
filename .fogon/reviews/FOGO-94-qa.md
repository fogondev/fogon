# FOGO-94 QA report

- Head: 98b1164 (pull request #126) · Base: develop 30cde91
- Environment: my sandbox cannot run `fogon qa run` (`<run dir>/.fogon: permission denied`) or bind ports. The human ran the evidence on the host (comment `q-fogo94-qa-runner`, choice `host-qa`). I did not run these tests myself.
- Budget: 0 exploratory scenarios

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 35 | PASS (host) | `ac35_the_pass_lists_the_linked_pull_requests_in_order_and_the_board_counts_them` |
| 35a, 35b, 35f, 35g | PASS (host) | `fogon-core` pass unit tests, `fogon-github`, `fogon-multica` tests in the 1892/1892 nextest run |
| 35c | PASS (host) | `ac35c_only_pull_requests_of_the_linked_repository_are_shown_and_capped_at_20`, `ac35c_an_issue_with_only_forks_has_no_pull_requests_and_ships_nothing` |
| 35d | PASS (host) | `ac35d_a_changed_check_run_announces_pass_changed_once` |
| 35e | PASS (host) | `ac35e_a_cycle_reads_at_most_ten_pull_requests_per_window_and_none_twice` |
| 36 | PASS (host) | `ac36_the_checks_are_the_verdicts_of_the_gate_stations_only` |
| 38 | PASS (host) | `ac38_a_failed_read_stops_the_request_and_leaks_nothing`, `ac38_without_gh_or_signed_out_the_pass_says_why_and_asks_gh_once_per_window` |
| 38b | PASS (host) | `ac38b_a_merged_pull_request_of_the_repository_ships_once_when_the_issue_is_done`, `ac38b_a_pull_request_still_open_never_ships_even_when_multica_says_merged` |
| 38c | PASS (host) | `ac38c_a_busy_pass_gives_502_while_the_daemon_keeps_answering`, `ac38c_the_github_deadline_ends_a_slow_request_as_github_failed` |
| 38d | PASS (host) | `the_routes_of_part_c7_are_the_contracts` |

CI on head 98b1164 (`gh pr checks 126`, run 48130578684 `ci`, 48130578123 `security`): test, coverage, lint, architecture, deny, gitleaks, semgrep, trivy all pass.

## Before and after / Reproduced bugs / Exploratory
Not run: runner unavailable in this sandbox; the `qa` gate is being retired by D77/FOGO-147. No bug is named in the issue.

## Repository hygiene
`git diff --name-only origin/develop...HEAD`: no `qa/**`, `scripts/**`, `.github/**`, binary or generated files. None flagged.

## Findings
None blocking. Note for the next person: the branch is behind `develop`; merge `develop` in before the CISO's pass.
