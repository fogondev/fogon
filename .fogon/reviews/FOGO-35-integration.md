# FOGO-35 integration report

Branch `fogon/FOGO-35`, PR #16, commit d7ffd9c. Result: **approved** (sixth run: re-run after the human's
macOS hang report, on the new head).

History: run 1 rejected (order-dependent cap test, fixed in bcd790d); runs 2 to 5 approved on successive heads;
security review approved round 4; the human then found the guard could hang on macOS (autofs `/home`) and sent it
back; the Developer pushed d7ffd9c (never touch automounted locations, 5 second fail-closed deadline, reason
`the guard could not decide in time`, present in `guard/mod.rs`).

The project has no docker compose environment (Rust workspace); the integration environment is `make check` plus CI.

## Local
- `make check` (fmt, lint, test, coverage, deny, machete, typos, arch, docs, scripts): green on macOS, the
  platform where the hang was observed.

## CI (PR #16)
- All green: lint, test, coverage, deny, architecture, semgrep, gitleaks, trivy.
