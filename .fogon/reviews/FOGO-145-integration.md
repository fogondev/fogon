# FOGO-145 integration

Head: 026bd45b9c24a1266b3d912d149452cc34ac8306 (PR #117, base develop).

- The project has no docker compose environment, so the gate is CI.
- `gh pr checks 117`: lint, deny, architecture, semgrep, gitleaks and trivy pass. `test` and `coverage` FAIL.
- develop is green on CI (run 48085419721), so the failure comes from this branch.
- DevOps cannot read the job logs (gh log cache and raw API are blocked for the role).
- A local run of the workspace tests fails only on the sandbox port bind (EPERM), so it proves nothing.

## Re-run on d4bb27b
- Checks: lint, deny, architecture, semgrep, gitleaks and trivy pass. `test` (3m47s) and `coverage` (3m25s) still FAIL (run 48092531910).
- Neither the Developer nor DevOps can read the job logs, so the failing test is unknown.

## Re-run on 8465e22
- `test` (3m28s) and `coverage` (3m31s) still FAIL (run 48094119237); the other six checks pass.
- The Developer could not reproduce locally either (sandbox denies port binding). The failing test is unknown without the job log.
- Rejection limit reached (3 of 3): escalated to the Chief of Staff.

## Final run on 39c9757 (approved)
- No compose environment in this project; CI is the gate.
- `gh pr checks 117`: architecture, coverage, deny, gitleaks, lint, semgrep, test and trivy all pass (run 48113139678 and 48113139871).
- The earlier failure came from the emulator seed missing the `infra` status; fixed by the Developer.
- Stage-1 dependency (FOGO-144) is merged into develop and develop is merged into the branch.

## Re-run on b97ab63 (after QA F1)
- The only change since 9d0adb8 is the deletion of the stray `out.log`; `git ls-files` no longer lists it.
- All eight checks pass (run 48114505505 and 48114505397). Approved.
