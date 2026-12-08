# FOGO-89 security review (CISO)

Part C2 of FOGO-85: collector, service board and issue titles. PR #65 (`fogon/FOGO-89` → `develop`).

## Pass 4: head `ab57c04`: **approved**

Re-review after the Architect re-applied the contract (`396232f`, design review pass 2 approved) and the issue went
back through integration and QA.

- **No code change since pass 3.** `git diff --stat 5ad462a ab57c04` touches only `.fogon/contracts/multica.yaml`,
  `.fogon/contracts/multica-emulator.yaml` and `.fogon/reviews/**`. Nothing under `crates/`, `qa/`, `Cargo.*` or
  `.github/`. The pass 3 review of the code stands.
- **F2 closed.** The contract now names `IssueSummary.title` and `created_at` (multica 1.4.0, emulator 1.3.0) and
  describes the untrusted-title rule the code applies (design review pass 2).
- **QA pass 2** imported: `.fogon/reviews/FOGO-89-qa.md` (replaces pass 1's report) and
  `.fogon/reviews/FOGO-89-qa/pass-6-live.evidence.md`. Names, size and UTF-8 checked; content identical to the
  attachments; the evidence differs from pass 5 only in the head SHA and timings.
- **DevOps F3 (flaky `test` on `7435301`).** A docs-only commit; the same code passed `test` and `coverage` on
  `cdf910a`. Not a security matter; it belongs in its own issue.

### Scanners (CI, `security` workflow run 47943145015, head `ab57c04`, conclusion success)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 147061595833 | pass |
| semgrep (`p/default`) | 147061595959 | pass |
| trivy (HIGH, CRITICAL) | 147061595240 | pass |

Architecture, deny and lint pass on the head too (run 47943144946); `test` and `coverage` were still running at
review time on this docs-only commit, and passed on `cdf910a` with identical code.

Open non-blocking notes S1 and S5 stay as in pass 3. Approved: zero blocking findings.

## Pass 3: head `5ad462a`: **approved**

Re-review after the Brasa pause: `develop` (`417c08b`) was merged into the branch (`ba54b35`), then the integration
report (`5ad462a`). QA report and evidence imported from QA's verdict: `.fogon/reviews/FOGO-89-qa.md` and
`.fogon/reviews/FOGO-89-qa/pass-5-live.evidence.md` (names, size and UTF-8 checked; content identical to the
attachments). QA approved with AC16–AC20 `PASS (CI)` by Andrew's decision and live usage scenarios unchanged.

### What changed in the PR's own code since pass 2

Compared the PR's production files at `0816258` (pass 2) and `5ad462a`. Develop alone changed `fogon-daemon/src/main.rs`
(signal handlers installed before the connection file is published) and `fogon-multica-emulator/src/seed.rs`
(`comments`, `wakeups`); both come from reviewed develop work and do not touch C2's logic. The one change to C2 code:

- **`IssueTitle::new`** (`fogon-core/src/metrics/domain/board.rs`): `escape_hidden` was removed from `fogon-core` on
  develop (memory moved to Brasa). The title now maps `\n`, `\t`, U+2028, U+2029 to a space and writes every control
  character and every `is_cf` character (`fogon-core/src/shared/domain/format_char.rs`, develop's single sanitizer
  list: Cf, separators, variation selectors, blank letters) as `<U+XXXX>`, then cuts to 200 characters. Bidi controls,
  zero-width characters, tags and terminal escapes are still escaped; the test
  `titles_are_escaped_one_line_and_cut_by_characters` is unchanged and passes. The adapter, sqlite read and engine
  paths are unchanged, so N1–N4 and S1–S3 still hold (S1 keeps `/bin/date`, S3 the fixed `500` body).

### Scanners (CI, `security` workflow run 47914665228, head `5ad462a`, conclusion success)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146961158313 | success, every step successful |
| semgrep (`p/default`) | 146961158937 | success, every step successful |
| trivy (HIGH, CRITICAL) | 146961159112 | success, every step successful |

The job log text could not be read in this run (the sandbox does not let `gh` write its log cache); the outcome is
from the run's job and step conclusions. The scanners fail their job on a finding (pass 1 and 2 logs). The other
required checks (architecture, coverage, deny, lint, test) pass in run 47914665220.

### Blocking findings

None.

### Non-blocking findings

- **F2 (DevOps) / QA F1, contract lost in the merge: must land before merge.** `.fogon/contracts/multica.yaml` on the
  branch is develop's 1.3.0 and still says `listIssues` titles "are ignored"; `multica-emulator.yaml` (1.2.0) has no
  `title` / `created_at`. The code reads, escapes and stores both. Trust boundary (4) of FOGO-85 ("parse only listed
  fields") and the rule that the adapter is coded against `multica.yaml` both need the contract to name these fields
  and the untrusted-title rule. Not exploitable, and the Developer cannot fix it, so it does not reject. The Architect
  re-applies the text of `84a95dd` as multica 1.4.0 and emulator 1.3.0, with the S4 wording (a malformed
  `created_at` skips that record). If that commit carries only that text, it needs no new CISO pass; any other change
  to the branch comes back to this gate. The Chief of Staff confirms it before the human merges.
- **S5. `is_cf` is narrower than the old hidden set.** It leaves visible U+034F (combining grapheme joiner),
  U+17B4–U+17B5, U+180B–U+180D and U+180F, private use and noncharacters, which `escape_hidden` escaped. None reorders
  text or hides a line; a title could still carry an invisible joiner. For the owner of `shared::is_cf`: consider the
  remaining `Default_Ignorable_Code_Point` ranges so every sanitizer gains them.
- **S1** (one `/bin/date` process per `GET /v1/service`) and **S4** (now part of F2) stay as in pass 2.

Approved: zero blocking findings, scanners green on the head.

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
