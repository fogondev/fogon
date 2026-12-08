# FOGO-93 integration report

Branch `fogon/FOGO-93` at `d017642`, PR #115. The project has no docker compose environment (Rust workspace, daemon API tested in process by CI), so the gate is CI plus mergeability.

| Check | Result |
|---|---|
| architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy | all pass (run 48085202254 and 48085202359) |
| Mergeability against `develop` | CONFLICTING (mergeStateStatus DIRTY) |

Rejected only for the conflict: `develop` moved after the last merge (PR #109, FOGO-144 was merged into `develop` after `d017642`), and the branch no longer merges cleanly. The branch must be updated from `develop` (normal merge, no force-push) and CI must be green again on the result.
