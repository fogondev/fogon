# FOGO-140 integration report

Result: rejected (2nd rejection).

- Branch now contains develop (merge ok), PR #106 is MERGEABLE.
- CI run 47978707521 (ci) and 47978707426 (security) on PR #106:
  - pass: lint, architecture, deny, gitleaks, semgrep, trivy
  - FAIL: test (1m40s), coverage (2m46s) - required checks
- DevOps could not read the CI logs: the sandbox blocks `gh` log download (cache dir not writable) and the guard blocks the raw API.
- Local `make check` in the DevOps sandbox stopped at nextest: `fogon-cli::doctor` tests panic on `bind: Operation not permitted` (fogon-multica/tests/support/mod.rs:84), because this sandbox cannot bind TCP. That is environmental and does not explain the CI failure.
- No docker compose environment in this project.
