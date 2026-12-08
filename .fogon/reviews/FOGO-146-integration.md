# FOGO-146 integration report

Branch `fogon/FOGO-146`, head 812b105, PR #118 (base `develop`).

- Environment: the repository has no `docker compose` file, so there is no environment to start or tear down; not applicable.
- CI on PR #118 (`gh pr checks 118`): architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass.
- Local `cargo nextest run --workspace --no-fail-fast`: failures only in tests that bind a local port, spawn a PTY or probe processes (EPERM in the DevOps sandbox: emulator, fogon-cli, fogon-qa-runner, host-runtime). CI `test` (unsandboxed) passes the same suite.
- No flaky test observed.

Result: approved.
