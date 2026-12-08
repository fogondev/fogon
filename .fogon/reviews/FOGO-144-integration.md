# FOGO-144 integration report (round 2)

Branch `fogon/FOGO-144`, head c27d1af, PR #109 (draft, base `develop`, mergeable).

| check | result |
|---|---|
| architecture, deny, lint, semgrep, trivy | pass |
| test (run 47996479852) | pass |
| coverage (run 47996479852) | pass |
| gitleaks (run 47996479869, job 147240940275) | fail, not caused by this PR |

Round 1 rejected on test, coverage and gitleaks. The developer fixed the gate tests (runtime `enable_io`, matching emulator token): test and coverage are green.

gitleaks: per the human's note on the issue, the finding is commit c65a9f1 on `fogon/FOGO-96` (fake PEM in the `scrub` tests). `security.yml` scans full history of every branch, so every open PR fails until PR #110 (`.gitleaksignore` for that one fingerprint) merges. I read the human's note, not the gitleaks log: my sandbox cannot read job logs. No gate was loosened.

`docker compose` and E2E were not run: the project's integration is this CI.
