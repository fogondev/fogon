# FOGO-43 security review (CISO)

Pull request: #23 (`fogon/FOGO-43` → `develop`), head `ffe68b9`.
Threat model: `.fogon/reviews/FOGO-41-design.md` on `fogon/FOGO-41`; spec `.fogon/specs/FOGO-41.md` (AC 11–16, 30, 31).

**Verdict: approved (0 blocking, 3 non-blocking).**

## Scanners (CI, `security` workflow run 47621822809, on `ffe68b9`)

| Scanner | Job | Result |
| --- | --- | --- |
| gitleaks | 145994399390 | pass |
| semgrep (`p/default`) | 145994399521 | pass |
| trivy | 145994399548 | pass |

The other required checks (lint, test, coverage, deny, architecture; run 47621822857) also pass.

## What the diff does, from a security view

- New read-only use case `usage_report` in `fogon-core`: groups stored runs by role, model and issue. All sums are
  checked (`checked_add`, `total()` → `MetricsError::Overflow`); no `f32`/`f64` and no `as` casts in the new code
  (AC 22 item of my checklist).
- `StoredRun.issue_key` is read by the SQLite store with `sea-query` (no SQL strings), scoped by `scope`, and
  re-validated through `IssueKey::new` on the way out.
- Text output: every label that comes from the state (role, provider/model, issue key) passes through `clean`, which
  replaces every control character with `?` (AC 16). JSON output is built with `serde_json`, which escapes control
  characters.
- `--no-collect`: no `contacting` line and no request; the test asserts 0 requests to the simulated server (AC 15).
- `serde_json` moves from dev to normal dependency of `fogon-cli`; it is already in the lockfile and approved in the
  spec. No new crate in the tree.
- The `## Demo` runs against the simulated server and shows stdout only: no host published (N6 of the design review).

## Blocking findings

None.

## Non-blocking findings

### N1: `--no-collect` still resolves the real token when it is set

- **Where**: `crates/fogon-cli/src/stats.rs`, `WithoutToken::var` and its use before `config::load`/`config::connect`.
- **Issue**: the spec's Security section says "`--no-collect` does not read it". The wrapper returns the real value
  first and only falls back to a placeholder when the variable is missing, so with the token set it is loaded and
  handed to `MulticaOrchestrator::new`. The fallback is also a name heuristic (`*TOKEN*`): a token variable named
  otherwise (e.g. `MULTICA_KEY`) still makes `--no-collect` fail, and any other templated field whose variable name
  contains `TOKEN` gets the placeholder.
- **Why not blocking**: no request is made under `--no-collect` (tested), the token stays inside the adapter's
  sensitive header setup, and it is never printed. There is no path for it to leave the process; the exposure is the
  same as any other command that loads `factory.yaml`.
- **Fix (part C or D)**: under `--no-collect`, do not resolve `orchestrator.token` at all (a load mode that skips it,
  or skip `config::connect`), instead of a name-based placeholder.

### N2: one state error path prints a stored value without the control-character replacement

- **Where**: `crates/fogon-sqlite/src/metrics.rs`, `corrupt("issue key", issue_key, "not valid")`, printed by
  `stats.rs` as `error: {error}`.
- **Issue**: the value is printed raw when it fails validation. It is only reachable with a tampered state file
  (issue keys are validated before they are stored), so the attacker already controls the user's file.
- **Fix**: name the row by its validated `remote_issue_id`, or pass the value through the same replacement.

### N3: AC 16 is tested at unit level only

- **Where**: `crates/fogon-cli/src/stats.rs` test `ac16_control_characters_are_replaced`.
- **Issue**: the binary tests do not plant an escape sequence in stored text and check stdout. Today every label goes
  through `clean`, so behavior is correct; a later renderer change could bypass it silently.
- **Fix**: in part C or D, add a binary test that stores a model name with `\u{1b}[2J` and asserts stdout has no ESC.

## Carried over from the design review

N1–N5 of `FOGO-41-design.md` belong to parts A and D and are not touched by this diff. N6 (Demo host) is respected.
