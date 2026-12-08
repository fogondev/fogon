# FOGO-144 integration report

Branch `fogon/FOGO-144`, head d3257a5, PR #109 (draft, base `develop`, mergeable).

## CI on the pull request (`gh pr checks 109`)

| check | result |
|---|---|
| architecture | pass |
| deny | pass |
| lint | pass |
| semgrep | pass |
| trivy | pass |
| **test** | **fail** (run 47993549425, job 147231299136) |
| **coverage** | **fail** (run 47993549425, job 147231299099) |
| **gitleaks** | **fail** (run 47993549431, job 147231298603) |

The failure logs could not be read from this sandbox (`gh run view --log-failed` cannot write its cache, and raw API access is denied by policy), so the causes are not diagnosed here. The developer's handoff names the likely suspects: the loopback tests (`fogon-multica/tests/gate.rs`, `fogon-multica-emulator/tests/gate_writes.rs`, `fogon-cli/tests/gate.rs`), never run locally, and coverage.

## Not run
`docker compose` and E2E: not run, since CI already fails.
