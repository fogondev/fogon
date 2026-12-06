# FOGO-55 security review (CISO), round 1

PR: https://github.com/fogondev/fogon/pull/31 (`fogon/FOGO-55` → `develop`), head `f5ee39d`. Threat model:
`.fogon/reviews/FOGO-54-design.md` (Part A scope only; the host probes and D1–D5 belong to FOGO-57).

**Verdict: approved (0 blocking, 2 non-blocking).**

## Scanners (CI, `security` workflow, run 47636719692, head `f5ee39d`)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 146041500963 | pass |
| semgrep (`p/default`) | 146041500649 | pass |
| trivy | 146041501101 | pass |

No high or critical findings. Other checks on the same head (run 47636719565): architecture, deny, lint, test pass;
coverage was still running at review time (a quality gate, not a security one).

## Review against the threat model (Part A)

- **No writes to Multica (AC 9):** `Orchestrator::runtimes` reuses the existing `GET /api/runtimes` mapping
  (`live_runtimes`, extracted unchanged from `snapshot`). The CLI test `it_only_reads_from_multica` asserts the full
  request log is `GET /api/workspaces`, `GET /api/config`, `GET /api/runtimes`. No new auth path or token handling.
- **No request when the connection fails (AC 5):** `runtimes()` is only called after `version()` passed; covered by
  a unit test (fake call log) and a CLI test.
- **State read-only, never created (AC 2):** `SqliteStateStore::open_read_only` returns `None` on `NotFound`
  (`symlink_metadata`), runs the existing `inspect::check` (read-only, not `immutable`), then connects with
  `read_only(true)`, `create_if_missing(false)`, `trusted_schema=OFF`, no migration, one connection. The CLI test
  asserts no file appears at the state path. A state error becomes `FAIL state: <reason>` with the path quoted.
- **Untrusted Multica text in the terminal:** display names go through `quote`, daemon ids and candidate ids through
  `safe` (which drops `Cc` plus the zero-width and bidi ranges), the same helpers as sync.
- **Sync unchanged (AC 7):** the planner maps each `RuntimeResolution` variant to the same text; sync and adopt tests
  pass unchanged in CI.
- **Secrets / dependencies:** no secret read, logged or printed; no new crate (`deny` green, no `Cargo.lock` change).

## Blocking findings

None.

## Non-blocking findings

### N1: `machine` is printed without `safe`/`quote`

- **Where:** `crates/fogon-core/src/factory/application/doctor.rs` (`Missing` / `Ambiguous` lines), same as
  `planner.rs:241,251`.
- **Issue:** the `machine` value from `factory.yaml` is interpolated raw. `factory.yaml` is trusted input (README), so
  this is not exploitable today, and the planner text has to stay byte-identical.
- **Fix:** when sync's messages may change, pass `machine` through `safe` in both places together.

### N2: `Check.name` is not printed through a sanitizer

- **Where:** `crates/fogon-cli/src/doctor.rs` `print_report`; spec "Data model" says the CLI prints the name through the
  sanitizer.
- **Issue:** today the name is built only from a validated runtime name and a constant provider id, so there is no
  injection path. In FOGO-57 role names and `<dir>` join it.
- **Fix:** FOGO-57 should route `Check.name` through the decision 7 sanitizer when it adds that sanitizer.

## For FOGO-57

Design findings D1–D5 remain open and will be checked at FOGO-57's security review.
