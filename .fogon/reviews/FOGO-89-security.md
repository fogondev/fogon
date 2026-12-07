# FOGO-89 security review (CISO)

Part C2 of FOGO-85: collector, service board and issue titles. PR #65 (`fogon/FOGO-89` → `develop`).

## Pass 2: head `0816258`: **approved**

Re-review of the delta since pass 1 (`bf19d0e..0816258`): commit `93048f3` (fix and hardening) and `0816258`
(integration report only).

- **S1: partly addressed, accepted.** `local_day` now runs `/bin/date`, not one found through `PATH`. It still starts
  one process per `GET /v1/service`; same user, authenticated endpoint, so it stays a non-blocking note (cache the
  offset per collector cycle when convenient).
- **S2: fixed.** `IssueTitle::new` maps U+2028 and U+2029 to a space, with a test (`board_tests.rs`).
- **S3: fixed.** `ServiceError::State` carries no detail; the `500` body is the fixed `the state could not be read`.
  The detail is now not logged either; a log line would help debugging, not security.
- **S4: open**, contract wording only; the Developer cannot edit contracts. For the Architect at the next change
  of `multica.yaml`.
- `fogon-markdown-memory/src/memory.rs`: two timing bounds in tests loosened (500 ms → 30 s, 100 ms → 5 s) to fix
  the integration flake. Tests only; the functional assertions are unchanged. No security impact.

Scanners (CI, `security` workflow run 47741010307, head `0816258`, conclusion success): gitleaks 146371955508 no leaks
found; semgrep 146371955502 339 rules on 568 files, 0 findings; trivy 146371955234 clean (HIGH, CRITICAL). The other
required checks (architecture, coverage, deny, lint, test) pass in run 47741010471.

Approved: zero blocking findings.

## Pass 1: head `30cb086`: **approved**

Production code reviewed by hand at `cbe48c2` (the later commit `30cb086` only adds the integration report):
`fogon-core` (`metrics/domain/board.rs`, `metrics/application/service.rs`, `collect.rs`, `ports.rs`),
`fogon-multica/src/usage.rs`, `fogon-sqlite` (`metrics.rs`, `migrations.rs`, `store.rs`, `schema.rs`), `fogon-daemon`
(`engine.rs`, `app.rs`, `main.rs`, `Cargo.toml`), the emulator seed and the contract changes. Threat model:
`.fogon/reviews/FOGO-89-design.md` and `.fogon/reviews/FOGO-85-design.md`.

### Scanners (CI, `security` workflow run 47739524717, head `30cb086`, conclusion success)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146367263690 | pass: no leaks found |
| semgrep (`p/default`) | 146367263412 | pass: 339 rules on 567 files, 0 findings |
| trivy (HIGH, CRITICAL) | 146367263782 | pass: clean, no security findings |

The other required checks (architecture, coverage, deny, lint, test) passed on the same head (run 47739524636).

### Design notes, checked in the code

- **N1, escape once at the boundary: done.** `IssueTitle::new` (`fogon-core/src/metrics/domain/board.rs`) uses the
  core `escape_hidden`, and `fogon-multica/src/usage.rs` (`issue_from`) builds it as it reads the row, so the state,
  the board and `fogon stats` never see a raw title. The sqlite read escapes again (`metrics.rs`, `board`), which is
  idempotent. Invalid-record warnings and collector errors carry a static reason, an ID or the orchestrator's error,
  never a title (test with a hostile terminal sequence in `fogon-multica/tests/usage.rs`).
- **N2, cut by characters: done.** `.chars().take(200)`; core test with `é` at the cut (`board_tests.rs`), end-to-end
  hostile title (U+202E, U+200B, 300 characters) in `fogon-daemon/tests/api.rs` (AC20).
- **N3, one line: done** for `\n` and `\t` (become a space); other controls such as `\r` are escaped. See S2.
- **N4, unknown `created_at`: done.** The rail and the pass sort unknown times last, then by key.
- **N5, desk exclusion:** nothing to do in C2; it stays a condition on any part that turns the desk on again.

### Other checks

- `GET /v1/service` sits behind the C1 envelope (token, `Host`, `Origin`); setup mode answers `409`; a `project`
  that is not a valid `Name` is `404` before any query, and one that is not in the factory is `404` too. No input reaches SQL other than as a bound value (sea-query).
- The Multica token now lives in the daemon (`main.rs` `load` → `MulticaOrchestrator`); it is not kept in `App`,
  `health` or `kitchen`, has no `Debug` path in `Engine`, and is never logged.
- `GET /v1/health` (authenticated, contract 401/403) now adds `last_success_at` and `last_error`; `last_error` is the
  orchestrator error text passed through `quote` (one escaped line): no token, no title.
- The `metric_issues` writes now use `BEGIN IMMEDIATE`, so the 5 s busy timeout applies (AC18). No new production
  dependency; `fogon-multica-emulator` is a dev-dependency only.

### Blocking findings

None.

### Non-blocking findings

- **S1. A process per board request, found through `PATH`.** `local_day` (`fogon-daemon/src/engine.rs`) runs
  `date +%z` with `tokio::process::Command::new("date")` on every `GET /v1/service`, and the daemon gains tokio's
  `process` feature for it. It crosses no boundary (same user, authenticated endpoint, the output is parsed strictly
  and falls back to UTC), but a client in a loop forks one process per request, and a different `date` earlier on the
  daemon's `PATH` decides the day. Expected: use `/bin/date`, or compute the offset once per collector cycle and cache
  it (or read it without a process).
- **S2. Unicode line and paragraph separators.** `escape_hidden` leaves U+2028 and U+2029 visible, so a title can
  still carry a line break that some renderers show. Expected: map them to a space with `\n` and `\t` in
  `IssueTitle::new`, with a test.
- **S3. State error text in the `500` body.** `ServiceError::State` returns the state's error message (for example
  `corrupt` quotes a stored value). It is escaped and holds no title or secret; a fixed message with the detail only
  in the daemon's log would be tidier.
- **S4. Contract wording.** `multica.yaml` 1.3.0 says a malformed `created_at` "fails the page, like a malformed
  `updated_at`"; the adapter skips that record with a warning naming its ID, which is what it already does for
  `updated_at`. The behavior is the safer one; the contract text should say so at its next change.

### Verdict

Approved: zero blocking findings, all three scanners clean on the head commit. The issue moves to `ready_for_human`.
