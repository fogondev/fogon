# FOGO-80 integration report

Commit checked: f6341ea. The project has no docker compose or E2E environment; the integration gate is the workspace test suite plus CI.

- `cargo nextest run --workspace --no-fail-fast`: 1134 passed, 2 failed (`fogon-evals::workspace materialize_builds_the_run_directory_from_the_case`, `fogon-host-runtime::host a_second_probe_that_times_out...`). Neither touches this change; the developer reports the first fails on clean `develop` on this machine. CI `test` (Linux) passes.
- `cargo fmt --check`, `cargo clippy --workspace --all-targets -D warnings`: clean.
- PR #55 checks: semgrep, test, architecture, deny, gitleaks, lint, trivy pass; coverage was still running at report time (developer measured 90.9% locally).
- Note: runner Ctrl-C is not handled (needs a signal crate, D39); flagged for the Chief of Staff.

## Re-run after human rejection (commit 979367e)

Fixes: shipped doctor scenario passes; a test runs every shipped scenario.
- fmt, clippy clean. nextest: 1133/1137; `fogon-evals materialize...` fails on this machine (pre-existing). Three `fogon-host-runtime` probe tests failed under full-suite load and passed when run alone (timing flake in code this change does not touch).
- CI at report time: lint, architecture, deny, gitleaks, semgrep, trivy pass; test and coverage pending.

## Re-run for commit 15a7fd1 (cleanup of interrupted runs at start, human's option C)

fmt, clippy clean. nextest 1142/1146: the same four failures as the previous run (`fogon-evals materialize...` pre-existing on this machine; three `fogon-host-runtime` probe tests that are load-dependent timing flakes and pass alone). CI at report time: gitleaks, semgrep, architecture, deny, trivy pass; lint, test, coverage pending.

## Re-run for commit b0b3729 (startup sweep trusts nothing under .fogon/tmp)

fmt, clippy clean. nextest 1144/1148: same four failures as before (`fogon-evals materialize...` pre-existing here; three `fogon-host-runtime` tests pass alone, 31/31). CI at report time: gitleaks pass; the rest pending.
