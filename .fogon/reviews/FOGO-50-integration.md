# FOGO-50 integration report

Project is a Rust CLI workspace with no docker compose environment; the integration gate is the full local check plus CI.

- `make check` (fmt, lint, test, coverage, deny, machete, typos, arch, docs, scripts) on `fogon/FOGO-50` at 7c2bfc3: exit 0.
- `gh pr checks 27`: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy all pass.
- Not covered: manual macOS Keychain run (spec criterion 32), pending for the human as the developer noted.

Result: approved.
