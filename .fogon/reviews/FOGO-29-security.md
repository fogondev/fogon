# FOGO-29 security review (CISO)

Pull request: fogondev/fogon#18 (`fogon/FOGO-29` → `develop`), head `b4ae831`. Code commit reviewed: `3797890`
(merge of `develop`, which includes FOGO-36). `b4ae831` adds only `.fogon/reviews/FOGO-29-integration.md`.
Threat model: `.fogon/reviews/FOGO-29-design.md`.

**Verdict: approved.** No blocking findings.

## Scanners

The scanners are not installed on this runtime (`semgrep`, `gitleaks`, `trivy`: command not found). I used the CI
`security` workflow results for commit `3797890` (run 47614488169). It runs the same commands the role prescribes:
`semgrep scan --config p/default --error --metrics off`, `gitleaks` and `trivy fs`. The only later commit adds one
markdown review file.

| Scanner | Result |
|---|---|
| semgrep (`p/default`, 334 rules, 189 files) | 0 findings (0 blocking) |
| gitleaks | no leaks found |
| trivy fs | Clean (no security findings detected) |
| trivy image | Not applicable: the feature builds no image |

## Manual review against the threat model

- **Deletion scope (design N3):** `git diff --stat origin/develop...HEAD` touches exactly the 4 files under
  `tools/roles/` (deleted), `crates/fogon-claude-code/src/lib.rs`, `crates/fogon-claude-code/tests/guard_parity.rs`,
  `docs/DESIGN.md`, `docs/PROGRESS.md`, and `.fogon/` artifacts of this issue. No gate file (`Makefile`, `.github/`,
  `scripts/`, `deny.toml`, `Cargo.toml` lints) is touched.
- **Guard and tests:** `lib.rs` and `guard_parity.rs` change only their module doc comments. No code, test case or
  `#[allow]` changes. `#![forbid(unsafe_code)]` is still in place.
- **`docs/DESIGN.md`:** exactly one changed line, `tools/roles/guard.py` → `fogon guard`, as the human approved.
- **No hidden dependency:** `tools/roles/` is gone and the branch contains `origin/develop`, so the `Makefile`
  `scripts` target no longer references it (FOGO-36). The only `tools/roles` mentions left outside `.fogon/` say it
  was retired or removed (spec AC 2).
- **Inputs, authorization, secrets, error messages, defaults, dependencies:** none added or changed.
- **Net effect:** the repository can no longer install the weaker Python hook by mistake. Rollback stays possible
  only through git history or an older `fogon` build, which the human accepted.

## Findings

### N1 (non-blocking, carried from design): stale `tools/roles/` in `.fogon/scope.md`

`.fogon/scope.md` ("Out of scope for the brigade") still lists `tools/roles/`. It is harmless; the Chief of Staff
owns that file.

### N2 (non-blocking): scanners missing on the CISO runtime

The CISO runtime has no `semgrep`, `gitleaks` or `trivy`. CI results stood in for them here, because CI pins the same
`p/default` ruleset. The scanners should be installed on the runtime so that this gate does not depend on CI.

## Residual risk

N1 of FOGO-26 (the agent user owns its own permission files) is unchanged.
