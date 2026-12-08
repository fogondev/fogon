# FOGO-84 integration report (DevOps)

Branch `fogon/FOGO-84` at f977b5d, up to date with `origin/develop`. PR 94 (draft, base `develop`).

## Result: not decided (blocked on CI)

- Docker Compose environment: the repository has no compose file; the product is a Rust CLI, so there is no
  service environment to start. E2E is `crates/fogon-cli/tests/e2e.rs`, run by nextest.
- `make fmt` and `make lint` (clippy, warnings as errors): green.
- `make check`, test step: stops at `fogon-cli::doctor` and others. Cause is the review sandbox, which denies
  binding a local port (`bind: Os { code: 1, kind: PermissionDenied }` at
  `crates/fogon-multica/tests/support/mod.rs:84`). It affects the doctor, login, init, stats, sync, emulator and
  daemon tests that start a loopback server. Not a code defect, but it means the full suite did not run here.
- Eval tests selected by name (`eval|container|interrupt|image`): 14 of 15 pass; the one failure is the same
  bind denial (`doctor the_eval_lines_follow_a_running_engine...`).
- CI on the pull request: `gh pr checks 94` reports no checks and `gh run list --branch fogon/FOGO-84` is empty.
  No required check has run, so the gate cannot be met.

Needed: CI runs on the PR (or a person runs `make check` outside the sandbox) and is green.

## Update: CI ran (run 47904475607) — rejected

`gh pr checks 94`: lint, architecture, deny, gitleaks, semgrep, trivy pass; `test` (job 146925446592) and
`coverage` (job 146925446507) fail. The job logs were not readable from the review sandbox (the log host is
not on the allow list), so the failing test names are not recorded here. A local `--no-fail-fast` run shows only
loopback-bind failures from the sandbox, so it does not reproduce a code failure either. `coverage` likely fails
because it runs the same suite.

## Update 2: head 066eb3a — rejected again

CI run 47905388015: lint, coverage, architecture, deny, gitleaks, semgrep, trivy pass; `test` (job 146928571473)
fails after 2m44s. Coverage passing means the suite compiles and the pty test fix may have worked, so the
failure is likely a different test (or a test that only fails under the `test` job's runner settings). The job
log is not readable from the review sandbox, so the test name is not recorded here.

## Update 3: head 30132c0 — approved

Branch merged with `develop` (includes PR 95, the broken-pipe test fix) and is up to date. CI run 47908192553:
lint, test, coverage, architecture, deny pass; gitleaks, semgrep, trivy pass (run 47908192315). All 8 checks green.
No compose environment exists in this repository (Rust CLI); E2E is `crates/fogon-cli/tests/e2e.rs`, run inside `test`.
Earlier red `test` runs were most likely the pty test (fixed in 066eb3a) and the broken-pipe flake fixed by PR 95.

## Update 4: head d7fd39d (security review fix B-1) — approved

CI run 47930193298 and 47930193343 on d7fd39d: lint, test, coverage, architecture, deny, gitleaks, semgrep and
trivy all pass. No compose environment exists in this repository (Rust CLI); E2E runs inside `test`.

## Update 5: head 7ffbe53 (failed turns say why) — approved

CI runs 47951251431 and 47951251274 on 7ffbe53: lint, test, coverage, architecture, deny, gitleaks, semgrep and
trivy all pass. No compose environment exists in this repository (Rust CLI); E2E runs inside `test`.

## Update 6: head 8c75c5a (D75, eval container runs Claude Code without its OS sandbox) — approved

Branch up to date with `develop`. CI on 8c75c5a: lint, test, coverage, architecture, deny, gitleaks, semgrep and
trivy all pass. No compose environment exists in this repository (Rust CLI); E2E runs inside `test`.

## Update 7: head 3a9cc7d (clone remote resolves in the container; stand-in reads issue metadata) — approved

Branch up to date with `develop`. CI on 3a9cc7d: lint, test, coverage, architecture, deny, gitleaks, semgrep and
trivy all pass. No compose environment exists in this repository (Rust CLI); E2E runs inside `test`.
