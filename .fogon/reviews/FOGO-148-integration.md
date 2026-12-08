# FOGO-148 integration report

- Branch `fogon/FOGO-148`, head 085db81, PR #119 (base `develop`, up to date with it).
- The repository has no docker compose environment, so there was no environment to start. The gate is CI plus the local test run.

## CI (`gh pr checks 119`)
- Green: lint, deny, architecture, gitleaks, semgrep, trivy.
- RED: `test` (job 147559633453) and `coverage` (job 147559632361), both in run 48089695648.
- `develop` at 0d51975 is green on the same workflows, so the failure comes from this branch.
- My sandbox cannot download the job logs (`gh run view --log` fails writing its cache; the raw API is blocked by my guard), so the failing test names are not in this report.

## Local run
- `cargo nextest run -p fogon-yaml -p fogon-claude-code -p fogon-core`: 766 passed.
- The other crates have many failures that are sandbox EPERM errors (port binding, git, file writes) and say nothing about the branch.
