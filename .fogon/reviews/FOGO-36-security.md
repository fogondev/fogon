# FOGO-36 security review

PR #17 (`fogon/FOGO-36` → `develop`), head `d070a4b`. Reviewer: CISO. Result: **approved**.

## Scope of the change

One file, `Makefile`: the `scripts` target no longer runs `python3 -m unittest discover -s tools/roles`; it still runs
`python3 -m unittest discover -s scripts`. The comment above the target is updated. Nothing else changes; `tools/roles/`
is untouched, as the issue requires.

There is no design review for this issue (infrastructure sub-issue of FOGO-29). The threat model that applies is
FOGO-26's (`.fogon/specs/FOGO-26.md`, part 3 "Retire `tools/roles/`", AC 16).

## Scanners

`semgrep`, `gitleaks` and `trivy` are still not installed on the agent host (`command not found` for all three). The
PR's CI ran the same tools on `d070a4b` in the `security` workflow (run 47614119065): `semgrep --config p/default`,
`gitleaks` and `trivy fs` all passed. No high or critical result. The `ci` workflow (run 47614119039) is green too,
including the `scripts` step.

## Review against the threat model

- **Gate loosening.** The change removes a test step from the quality gate. This is allowed here: the human asked to
  retire `tools/roles/` after the rollout of the Rust guard (FOGO-26 part 3), and the issue scopes exactly this step.
  The `scripts` target, the `architecture` check and every other gate stay as they were; CI still calls
  `make scripts`.
- **Coverage of the guard.** The guard that is enforced now is the Rust one (`fogon guard`, observed active on this
  host during the review). Its behavior keeps CI coverage through `crates/fogon-claude-code/tests/guard_parity.rs`,
  which mirrors the cases of `tools/roles/test_guard.py`. The Python tests only covered code that is no longer
  installed.
- **Secrets, inputs, dependencies.** None touched.

## Findings

### Blocking

None.

### Non-blocking

- **N1 — untested rollback window.** Between this merge and FOGO-29's, `tools/roles/guard.py` and `install.sh` stay in
  the repo as the documented rollback path (FOGO-26 "Rollout" step 5) but are no longer tested in CI. Risk is low and
  the window is short; if a rollback is ever needed in that window, run `python3 -m unittest discover -s tools/roles`
  by hand first. No change expected in this PR.
- **N2 — scanners on the host (repeat of FOGO-35).** DevOps should install `semgrep`, `gitleaks` and `trivy` on the
  agent host so the CISO can run them as the role requires.
