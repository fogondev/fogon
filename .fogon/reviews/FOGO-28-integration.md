# FOGO-28 integration report

The project is a Rust CLI workspace with no docker compose environment. The integration gate is the full local check plus CI.

- Commit: 275fe81 (branch `fogon/FOGO-28`, PR #12)
- `make check` (fmt, clippy, nextest, doctests, coverage, deny, machete, typos, architecture, docs, tools/scripts tests): exit 0
- `gh pr checks 12`: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass
- Result: approved
