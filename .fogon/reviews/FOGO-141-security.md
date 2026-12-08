# FOGO-141 security review (CISO)

Pull request #102, head `c5aebf98e4c8cc2dada714e6ac02a7b180e72653`. Threat model: `.fogon/reviews/FOGO-141-design.md`.
Verdict: **approved**, no blocking findings.

## Scanners (CI, head c5aebf9)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | `security` 47931519744 | success |
| semgrep (`p/default`) | `security` 47931519744 | success |
| trivy | `security` 47931519744 | success |

Other required checks on the same head (`ci` 47931519979): architecture, coverage, deny, lint, test, all success.
QA's pending `test`/`coverage` note is resolved by this run.

## QA report

`FOGO-141-qa.md` and `pass-1-staging.evidence.md` imported after the name, encoding and size checks. QA's runner
scenarios could not reach the changed code (the QA sandbox cannot bind loopback) and QA says so; behavior is
proven by the binary and unit tests that ran green in CI.

## Diff review against the threat model

- **Only one token writer.** `write_private` is called once (`connection.rs:75`) with `temp` built from
  `staging` (`connection.rs:68`). No other code path writes the token.
- **Staging directory checks** (`prepare_staging`): `symlink_metadata`, refuses a non-directory, a symlink, and
  `mode & 0o022 != 0`; creates `0700` when missing. Matches spec step 3.
- **Leftover temp** (FOGO-88 N1): `remove_file` before `create_new`, "not found" ignored, any other error stops
  before anything is written. On a symlink it removes the link only.
- **Owner checks** on both `~/.fogon` and `~/.fogon/fogond` before the rename; any failure after the write removes
  the temp file. No copy fallback. Every error path from spec step 7 checked in code.
- **Sandbox**: `deny_read` has 5 entries including `~/.fogon/fogond`; comment cites B2 and FOGO-139 N3. `allowWrite`
  unchanged (no `~/.fogon`); the test asserts both.
- **Tests**: the unit test uses `tempfile::tempdir()` as home (design N3 resolved). Binary tests assert the
  staging directory is `0700` and empty, that only `fogond.json` holds the token, and that a file, a symlink
  (target stays empty) and a `0777` directory are refused with one line and no token on disk.
- Error messages name paths only, never the token. No new dependency (`tempfile` was already a dev-dependency:
  `deny` and `machete` green). No input from roles reaches `publish`; roles cannot write under `~/.fogon`.

## Findings

No blocking findings.

- **N1 (non-blocking, carried from design):** the installer does not create `~/.fogon/fogond`. On Linux
  (bubblewrap) a `denyRead` entry for a path that does not exist yet may be skipped, so the protection would hold
  only after fogond has run once. macOS (the pilot) is covered. The PR states it. Suggest a follow-up issue if
  Linux role hosts are planned; the same gap already exists for `~/.fogon/fogond.json`.
- **N2 (non-blocking, rollout):** the new `denyRead` entry reaches roles only after the human reinstalls role
  permissions. Stated in the PR; the hand-off to the human must say it.
- **N3 (note):** FOGO-88 N2 (`stop_signal`) remains out of scope.
