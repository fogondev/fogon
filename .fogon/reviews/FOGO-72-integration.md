# FOGO-72 integration report

Branch `fogon/FOGO-72` at `cb8e839`, PR #50. Result: **rejected**.

## Environment
The project has no `docker-compose` environment; the product is a CLI. The integration gate is therefore CI on the
pull request. No agent runs the real eval container (spec), so no Docker run was made here.

## CI (`gh pr checks 50`)
| check | result |
|---|---|
| architecture, coverage, deny, gitleaks, lint, test | pass |
| semgrep | **fail** |
| trivy | **fail** |

## Failures (both come from `evals/harness/Dockerfile`: no `USER` instruction)
- semgrep: `dockerfile.security.missing-user-entrypoint.missing-user-entrypoint` (blocking): "Ensure that the last USER in a Dockerfile is a USER other than 'root'."
- trivy: `DS-0002 (HIGH): Specify at least 1 USER command in Dockerfile with non-root user as argument`.

The run passes `--user <host uid>:<host gid>` at runtime, so the practical risk is low, but the scanners are required
gates and the image should be non-root by default too (defence in depth if someone runs it without the flag).

## Expected fix
Add a final `USER` with a non-root numeric id (for example `USER 65534:65534`) after the root-owned installs. The
tools are root-owned and world-executable, so nothing else should change. Do not add scanner ignores or loosen
the semgrep/trivy configuration. Re-run the opt-in preflight test on Colima after the change.
