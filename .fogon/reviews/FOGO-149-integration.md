# FOGO-149 integration report

Head: 78b094fd6625b6c3178de607139af81fa100f497 (PR #128)

- Compose/E2E environment: the repository has no compose file or Dockerfile, so there is nothing to start. The binary-level tests run in the CI `test` job.
- `gh pr checks 128` (runs 48126368697 and 48126369513): architecture, coverage (4m0s), deny, gitleaks, lint, semgrep, test (3m40s) and trivy all pass.
- The `fogon-cli` and `fogon-multica` tests that the Developer could not run locally (port binding) ran in the CI `test` job and passed.
- No flaky test observed.

Result: approved.
