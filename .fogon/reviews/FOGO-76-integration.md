# FOGO-76 integration report

Project is a Rust CLI: no docker compose environment exists, so the gate is the CI on Linux plus a local run.

- PR #57 (draft, base develop): all required checks green on Linux: lint, test (includes `fogon-cli::qa_scenarios`
  running login-tty and init-machine through the runner), coverage, architecture, deny, gitleaks, semgrep, trivy.
- Local `make check` on macOS: `fogon-cli::qa_scenarios every_shipped_scenario_passes_on_the_committed_tree` PASS.
  One failure, `fogon-evals::workspace materialize_builds_the_run_directory_from_the_case`, macOS-only and
  reported by the Developer as failing on clean develop too; it passes in Linux CI.
- Not run: docker compose (none in the repo).

## Pass 2 (after security rejection, commit 650be9f)

All eight required checks on PR #57 green again on Linux (lint, test, coverage, architecture, deny, gitleaks, semgrep, trivy).
