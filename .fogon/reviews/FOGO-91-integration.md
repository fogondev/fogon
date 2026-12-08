# FOGO-91 integration report

Branch `fogon/FOGO-91`, PR #108 (draft, base `develop`).

## Environment
The repository has no `docker compose` file; integration is CI plus the tests that spawn the real `fogond`.

## CI on PR #108 (`gh pr checks 108`)
- pass: architecture, deny, gitleaks, semgrep, trivy
- FAIL: lint (46s), test (3m27s), coverage (3m29s)

## Reproduced locally
- `make fmt lint docs machete`: green.
- `make typos`: FAIL
  `crates/fogon-core/src/metrics/application/activity_tests.rs:218:35: factorys -> factors, factories`
  (fn `an_agent_that_is_not_the_factorys_gives_an_empty_page_without_reading`). This is the `lint` job failure.
- `make test`: the sandbox cannot bind ports or spawn the emulators (`Operation not permitted`), so the daemon tests
  (AC27, AC27d, AC28, AC28d, C4 contract test) and many emulator tests cannot run here. The CI log of the `test` and
  `coverage` jobs cannot be read from this sandbox (gh cannot write its cache). The failing test is not identified.

## Verdict
Rejected. Fix the typo, then read the `test` and `coverage` logs in CI and fix what fails. Nothing is approved
while CI is red.
