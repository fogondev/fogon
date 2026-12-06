# FOGO-66 integration report

Branch `fogon/FOGO-66`, PR #39 (head b8fcf3a).

- Environment: the project has no `compose*.yaml` and no services; the E2E surface is the `fogon-mcp serve` binary,
  driven over stdio by `crates/fogon-mcp/tests/serve.rs` (initialize, tools/list vs contract, recall with and
  without query, role isolation, project-scope note, bad flags).
- `cargo nextest run -p fogon-core -p fogon-markdown-memory -p fogon-mcp -p fogon-claude-code`: 407/407 passed.
- Full `make check` locally: one failure, `fogon-claude-code::guard_parity a_one_mebibyte_command_is_decided_in_linear_time`
  (a timing test, 6.3 s under full-workspace load). The PR does not touch `fogon-claude-code`; the test passes when
  run alone. Not caused by this change, but worth watching as a flaky test.
- CI on the PR (`gh pr checks 39`): architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass.
- Not verified: AC 26 socket check only runs on Linux (it ran in CI `test`).
