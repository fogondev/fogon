# FOGO-145 integration

Head: 026bd45b9c24a1266b3d912d149452cc34ac8306 (PR #117, base develop).

- The project has no docker compose environment, so the gate is CI.
- `gh pr checks 117`: lint, deny, architecture, semgrep, gitleaks and trivy pass. `test` and `coverage` FAIL.
- develop is green on CI (run 48085419721), so the failure comes from this branch.
- DevOps cannot read the job logs (gh log cache and raw API are blocked for the role).
- A local run of the workspace tests fails only on the sandbox port bind (EPERM), so it proves nothing.
