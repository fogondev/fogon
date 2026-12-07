# FOGO-83 integration report

Head: `e4e00b3` (branch `fogon/FOGO-83`, PR #56).

- No compose environment in this repo (Rust CLI), so the docker compose steps do not apply.
- `gh pr checks 56`: architecture, coverage, deny, gitleaks, lint, semgrep, test and trivy all pass.
- Earlier local run on `0a2c5f9`: `make fmt lint` passed. nextest 1136/1137. The failing test (`materialize_builds_the_run_directory_from_the_case`) also failed on the base commit locally because of `safe.bareRepository=explicit` in the local git config. It passes in CI at the current head.

Result: approved.
