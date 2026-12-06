# Integration report FOGO-77

Project has no docker compose environment (Rust CLI); the integration environment is the workspace test suite plus CI.

- Branch `fogon/FOGO-77` @ ef0b402 (PR #58 head).
- `make check` locally: fmt, lint, typos, arch, docs, scripts, machete, deny green. `cargo nextest run --workspace --all-features --no-fail-fast`: 1239/1240 pass, including `fogon-cli::qa_scenarios`.
- The one local failure, `fogon-evals::workspace materialize_builds_the_run_directory_from_the_case` (`git ls-tree main` empty), is specific to this machine; `fogon-evals` is untouched by the PR and the same test passes in CI.
- CI on PR #58 (`gh pr checks 58`): lint, test, architecture, coverage (>=80%), deny, gitleaks, semgrep, trivy all pass.

Result: approved.
