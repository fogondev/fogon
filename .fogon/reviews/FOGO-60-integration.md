# FOGO-60 integration

Project is a Rust CLI workspace: no docker compose / E2E environment exists, so the gate is `make check` + CLI smoke + PR CI.

- `make check` (fmt, clippy, nextest 691 passed, coverage >= 80, deny, machete, typos, arch, docs, scripts): exit 0.
- `fogon eval check`: ok (6 cases, rubric v1, 12 records, 0 scripted).
- `fogon eval grade` on the 6 `*.pass.json` records: all PASS, exit 0. On the `*.fail.json` records: FAIL with expected effect diffs.
- PR #34 CI: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass.
