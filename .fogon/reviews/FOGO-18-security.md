# FOGO-18 security review (CISO): PR #3, `deny.toml` exception for `encoding_rs`

Gate: `security_review`. Pull request: https://github.com/fogondev/fogon/pull/3, head `dbf71ad`
(`fogon/FOGO-18` → `develop`). Kind: infrastructure (DevOps). Context: ADR 0003 on `fogon/FOGO-17`
(`.fogon/adr/0003-yaml-library.md`). This sub-issue had no separate design review; the threat model below is the
supply-chain one for a license-gate change.

**Verdict: approved.** No blocking findings. Two non-blocking findings (S1, S2).

## Scanners

The scanners are still not installed in the CISO runtime (`semgrep`, `gitleaks`, `trivy`: command not found). I used
the PR's `security` workflow, run 47521524966, on the merge commit `2a0b7c6` (= head `dbf71ad` merged into
`develop` `70f9ac7`), all jobs `success`:

| Scanner | Command (from the CI log) | Result |
| --- | --- | --- |
| semgrep 1.188.0 | `semgrep scan --config p/default --error --metrics off` | 0 findings (405 rules, 92 files; 6 skipped by `.semgrepignore`) |
| gitleaks 8.30.1 | `gitleaks git /repo --redact --verbose --exit-code 1`, full history | `no leaks found` (41 commits) |
| trivy 0.70.0 | `trivy fs .`, scanners `vuln,secret,misconfig`, severity `HIGH,CRITICAL`, `ignore-unfixed: true` | `Cargo.lock`: 0; no misconfig targets |

No high or critical result. `ci / deny` (cargo-deny) is also green on the PR.

## Review against the threat model

The diff is 3 added lines in `deny.toml` (one exception and a two-line comment); no other file changes.

| # | Threat / control | Result |
| --- | --- | --- |
| T1 | Gate loosened without human approval | The human approved option A including this exception (ADR 0003, status "accepted", quote of the human on FOGO-17). OK |
| T2 | License widened globally, other crates silently gain `BSD-3-Clause` | `allow` list unchanged; exception keyed to `crate = "encoding_rs"` only, same pattern as `subtle`. OK |
| T3 | Other gates touched (advisories, bans, sources, wildcards) | Unchanged. OK |
| T4 | Exception does not actually cover the crate's expression | `encoding_rs` is `(Apache-2.0 OR MIT) AND BSD-3-Clause`; the global allow covers the left side and the exception the right side, so it is satisfied. OK |
| T5 | Dependency added out of scope | No `Cargo.toml` / `Cargo.lock` change; the dependency comes in FOGO-17. OK |
| T6 | `BSD-3-Clause` obligation (notice retention) | Permissive, compatible with MIT OR Apache-2.0; no copyleft. Attribution of third-party licenses for binary distribution is a general release concern, not specific to this change. OK |

## Findings

### S1 (non-blocking): exception is not pinned to a version, and is not exercised yet

- **Where:** `deny.toml:24`.
- **Issue:** the exception applies to any version of `encoding_rs`, so a future release with a different license
  mix would still get `BSD-3-Clause` without review (cargo-deny would still reject any *other* new license). Also,
  `encoding_rs` is not in the tree yet, so CI cannot prove the exception works; DevOps said so in the handoff.
- **Fix suggested:** accept as is (consistent with `subtle`). The FOGO-17 PR's `ci / deny` job is the real check of
  the acceptance criterion; the FOGO-17 security review must confirm it is green with `serde-saphyr` 2.2.0 added and
  that no crate other than `encoding_rs` needed `BSD-3-Clause`. Optionally pin with `crate = "encoding_rs@0.8"`
  later, for both exceptions.

### S2 (non-blocking, process): scanners still missing in the CISO runtime

- **Where:** CISO agent runtime (repeat of FOGO-15 S3).
- **Issue:** the review relies on CI logs instead of a local run.
- **Fix suggested:** install `semgrep`, `gitleaks` and `trivy` in the CISO runtime.

## Residual risk

Very low. The change only lets one named, widely used Mozilla crate pass the license gate under a permissive
license the project already accepts for `subtle`.
