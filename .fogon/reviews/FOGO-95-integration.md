# FOGO-95 integration report

Branch `fogon/FOGO-95` at 3153bfd, draft PR #116. Result: **rejected**.

## Checks (`gh pr checks 116`)
- gitleaks: FAIL (job 147311355571, 12 s). I could not read the log (the DevOps policy blocks `gh run view --log-failed` and the raw API, and `gitleaks` is not an allowed command).
- lint, test, coverage: still pending when checked. Not green, so not proven.
- semgrep, architecture, deny, trivy: pass.

## Environment
The repository has no compose file, so there is no docker environment to start. `fogond` is a local daemon tested through `crates/fogon-daemon/tests/api.rs`; the Developer could not run those tests locally (sandbox forbids port binding) and I did not run them either.

## Verdict
A required check is red and three are unproven, so I do not approve.
