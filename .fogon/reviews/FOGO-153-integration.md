# FOGO-153 integration report

Branch `fogon/FOGO-153`, PR #134 (head 7e82f2a).

- Environment: the repository has no `docker compose` environment (desktop part, no services), so there was nothing to start. The E2E for this part is the CI job `web-e2e`.
- CI (`gh pr checks 134 --watch`): all checks passed: architecture, biome-rules, changes, coverage, deny, gate, gitleaks, lint, semgrep, test, trivy, web-bundle, web-e2e, web-licenses, web-lint, web-test. `crate` skipped by design.
- The bundle-size budget (`web-bundle`), the design rules and their tests (`web-test`, `web-lint`) ran in CI.
- Not checked: the exact copyright holder wording in the guide header against Rakazo's LICENSE (open point from the Developer); not a CI matter.
