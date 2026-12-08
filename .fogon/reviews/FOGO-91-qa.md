# FOGO-91 QA report (pass 2)

- Head: 719fee1 (PR #108) · Base: develop 5776c55
- Environment: macOS (Darwin 25.2). The sandbox cannot bind ports (D74), so `fogon qa run` was not executed; behavior criteria are PASS (CI) against the tests that spawn the real `fogond`, as the issue allows.
- Budget: 0 exploratory scenarios (not tried: wrong input, Ctrl-C, second run; needs a live fogond)

## Acceptance criteria
| AC | Result | Evidence |
| --- | --- | --- |
| AC27, AC27b-d (activity, filters, cursor paging) | PASS (CI) | `test`, run 48001309350 on ce85d3d (daemon API tests spawn fogond) |
| AC28, AC28b, AC28e (stats, CLI byte-identical) | PASS (CI) | `test` same run; CLI golden tests `stats_golden.rs` |
| AC28c, AC28d (N4 bounded board read) | PASS (CI) | `test` same run |
| coverage, lint, architecture, deny, semgrep, trivy | PASS (CI) | `ci` run 48001309350 success; trivy/semgrep security run passes |
| gitleaks | NOT RUN as a pass | fails on FOGO-96 fixture (`untrusted.rs:164`), fixed by PR #110; must be green before merge |

ce85d3d and the head 719fee1 differ only in `.fogon/reviews/FOGO-91-integration.md` (checked with git diff); the CI run on 719fee1 was still pending when I judged.

## Before and after
Not run (no runner). The only code delta since the previous QA pass is 5 lines of longer waits in `crates/fogon-daemon/tests/api.rs`.

## Reproduced bugs
None named.

## Exploratory
None run.

## Repository hygiene
None flagged: no profraw, target/, .DS_Store or temp files, and no changes to `qa/scenarios/**` or `qa/seeds/**`.

## Findings
### F1 (minor): CI flakiness under load
`test` was red on 7db89bb and `coverage` on 58bccfd with no relevant code change, then green. The Developer lengthened the waits in the daemon tests. If it recurs, capture the test name from the log.
### F2 (minor): gitleaks, FOGO-96 fixture, see above.
