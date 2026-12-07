# FOGO-141 QA report

- Head: c5aebf98e4c8cc2dada714e6ac02a7b180e72653 (pull request #102) · Base: develop d2bc4be78c3299146bdaaad5d4cb3197e22a8d9c
- Environment: macOS (Darwin 25.2.0), the agents' user, runner `fogon qa run`
- Budget: 2 scenarios run, well under 10 exploratory / 45 min

## Limit of this pass

The QA sandbox does not allow binding a loopback port (`Operation not permitted`). `fogond` binds its listener
before it publishes the connection file, so on this machine it can never reach the code this change touches.
Both scenarios exit 1 with `cannot listen on 127.0.0.1:{port}: Operation not permitted` on head and base.
The "PASS" of `staging-is-a-file` is therefore vacuous and is NOT counted as evidence. Behavior criteria are
judged by code review of the diff against the spec plus the CI `test` job (which runs the binary tests unsandboxed).

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 1 | PASS (CI) | test `the_token_is_staged_only_inside_the_private_directory` (crates/fogon-daemon/tests/api.rs); ci run 47930938118 (success, commit 7f6f071, code identical to head) |
| 2 | PASS (CI) | test `a_bad_staging_directory_stops_the_start_and_writes_nothing` (file and symlink cases); same run |
| 3 | PASS (CI) | same test, `0777` case; same run |
| 4 | PASS (CI) | second start in the same test asserts `0700` and empty; same run |
| 5 | PASS (CI) | unit test `a_leftover_temp_file_does_not_stop_the_start` in connection.rs; same run |
| 6 | PASS (CI) | step 7 of `publish` removes the temp file; covered by AC2/AC3 checks; code read |
| 7 | PASS (CI) | `every_role_runs_bash_in_the_os_sandbox` extended; render.rs lists `~/.fogon/fogond`; same run |
| 8 | PASS | module doc of connection.rs names the staging directory (read in the diff) |
| 9 | PASS (CI), partly pending | lint, architecture, deny, gitleaks, semgrep, trivy pass on head; `test` and `coverage` were still pending on head run 47931519979 at report time; the previous run 47930938118 on the code-identical commit 7f6f071 was green. Head commit c5aebf9 only adds a docs file. |

Real-environment run of `fogond` start/stop: NOT RUN here (sandbox blocks loopback bind). For the human at The Pass:
start `fogond`, list `~/.fogon/fogond/` (expect `0700`, empty), and reinstall role permissions so the new
`denyRead` entry reaches the roles (rollout note in the spec).

## Before and after

`staging-is-a-file` and `start-twice`: no difference between base and head; both stop at the loopback bind, so
this says nothing about the change.

## Reproduced bugs

None named in the issue.

## Exploratory

Staging path that is a regular file, and two starts on one home: both blocked by the sandbox. Not tried for the
same reason: two runtimes, unwritable `~/.fogon`.

## Repository hygiene

The pull request adds only `.fogon/specs/FOGO-141.md`, `.fogon/reviews/FOGO-141-{design,integration}.md`, and
source/test files. No generated or binary artifacts. No change to `qa/scenarios/**` or `qa/seeds/**`.

## Code review notes

- `prepare_staging` uses `symlink_metadata`, refuses file/symlink/group-or-other-writable directory, creates `0700`.
- Leftover temp removed before `create_new`; any failure after write removes the temp file.
- `check_owner` applied to both directories. No new dependency.

## Findings

None.
