# FOGO-20 security review (CISO): PR #5, `deny.toml` exception for `foldhash`

Gate: `security_review`. Pull request: https://github.com/fogondev/fogon/pull/5, head `9909c96`
(`fogon/FOGO-20` → `develop`). Kind: infrastructure (DevOps). Context: ADR 0004 on `fogon/FOGO-19`
(`.fogon/adr/0004-sqlite-state-libraries.md`, status accepted) and the human's decision D39 on FOGO-19. This
sub-issue had no separate design review. The threat model below covers the supply-chain risk of a change to the license gate.

**Verdict: approved.** No blocking findings. Two non-blocking findings (S1, S2).

## Scanners

The scanners are still not installed in the CISO runtime (`semgrep`, `gitleaks`, `trivy`: command not found). I used
the PR's `security` workflow, run 47572460921 (event `pull_request`, head `9909c96`, merge commit `3115f55` =
`9909c96` merged into `develop` `114c76e`). Every job finished with `success`:

| Scanner | Command (from the CI log) | Result |
| --- | --- | --- |
| semgrep 1.188.0 | `semgrep scan --config p/default --error --metrics off` | 0 findings (405 rules, 110 files; 7 skipped by `.semgrepignore`) |
| gitleaks 8.30.1 | `gitleaks git /repo --redact --verbose --exit-code 1`, full history | `no leaks found` (53 commits) |
| trivy (trivy-action v0.36.0) | `trivy fs .`, scanners `vuln,secret,misconfig`, severity `HIGH,CRITICAL`, `ignore-unfixed: true`, `exit-code: 1` | job green, so 0 high or critical results |

No high or critical results. `ci / deny` (cargo-deny) and the other `ci` jobs (lint, test, coverage, architecture) are
also green on the PR.

## Review against the threat model

The diff adds 3 lines to `deny.toml`: one exception and a two-line comment. No other file changes.

| # | Threat / control | Result |
| --- | --- | --- |
| T1 | Gate loosened without human approval | The human approved the `Zlib` exception for `foldhash` only (D39, FOGO-19 comment). ADR 0004 "Decision" item 2 records it. OK |
| T2 | License widened globally, so other crates silently gain `Zlib` | The global `allow` list is unchanged. The exception is keyed to `crate = "foldhash"` only, the same pattern as `subtle` and `encoding_rs`. OK |
| T3 | Other gates touched (advisories, bans, sources, wildcards, other exceptions) | Unchanged. OK |
| T4 | The exception does not cover the crate's license expression | `foldhash` 0.2.0 is `Zlib` only (ADR 0004 tree), so the exception covers it completely. OK |
| T5 | A dependency added out of scope | No `Cargo.toml` or `Cargo.lock` change. The dependencies arrive in FOGO-19. OK |
| T6 | Obligations of the `Zlib` license | Permissive, OSI and FSF approved, no copyleft, and no notice is required in binaries. Compatible with MIT OR Apache-2.0. OK |
| T7 | The comment misrepresents the decision | The comment cites FOGO-19/FOGO-20, D39 and ADR 0004 and states "per-crate, not a global allow". Accurate. OK |

## Findings

### S1 (non-blocking): the exception is not pinned to a version and is not exercised yet

- **Where:** `deny.toml:28`.
- **Issue:** the exception applies to any version of `foldhash`, so a future release with a different license mix
  would still get `Zlib` without review. cargo-deny would still reject any *other* new license. Also, `foldhash` is
  not in the tree yet, so this PR's `ci / deny` cannot prove the exception works.
- **Suggested fix:** accept it as is, for consistency with `subtle` and `encoding_rs`. The FOGO-19 security review
  must confirm that `ci / deny` is green with `sqlx` / `sea-query` added and that no crate other than `foldhash`
  needed a new license. Optionally, pin all per-crate exceptions to a version later (`crate = "foldhash@0.2"`).

### S2 (non-blocking, process): scanners still missing in the CISO runtime

- **Where:** CISO agent runtime (repeats FOGO-15 S3 and FOGO-18 S2).
- **Issue:** the review relies on CI logs instead of a local run. The role policy also does not allow `cargo deny`
  locally.
- **Suggested fix:** install `semgrep`, `gitleaks` and `trivy` in the CISO runtime.

## Residual risk

Very low. The change lets one named crate pass the license gate. That crate is a small hash function pulled in by
`hashbrown` (rust-lang), and its license is a short permissive one with no copyleft.
