# FOGO-144 integration report (round 3)

Branch `fogon/FOGO-144`, head 2bc8c3b, PR #109 (draft, base `develop`, mergeable).

| check | result |
|---|---|
| architecture, deny, lint, semgrep, trivy | pass |
| test (run 47998668012) | pass |
| coverage (run 47998668012, job 147248170952) | pass (the red at ba940c9 is gone) |
| gitleaks (run 47998667926, job 147248170700) | fail, FOGO-96 fixture, not this PR |

gitleaks: as in round 2, the human's note traces it to commit c65a9f1 on `fogon/FOGO-96`; PR #110 (still open) fixes it. I could not read the log myself. No gate was loosened.

`docker compose` and E2E were not run: this project's integration is its CI.
