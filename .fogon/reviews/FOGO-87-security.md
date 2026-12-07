# FOGO-87 security review

- PR: https://github.com/fogondev/fogon/pull/60 (`fogon/FOGO-87` -> `develop`), head `cad9f6cef41ffaf2f63fcd3194ab8df6c21033a5`
- Gate: security_review
- Result: **approved**, 0 blocking, 1 non-blocking

## Scope of the change

One file, `deny.toml`, +3 lines: a reason comment and
`{ allow = ["BSD-3-Clause"], crate = "matchit" }` in `[licenses].exceptions`. No dependency added,
no `allow` list change, no change to `[bans]`, `[sources]` or `[advisories]`.

## Threat model

There is no design_review for this issue (infrastructure sub-issue of FOGO-85). The relevant risk is
supply-chain policy drift: a license gate loosened wider than the human approved.

- Human approval: confirmed on FOGO-85 (Andrew's answers, D58/D59, item 5): "a BSD-3-Clause exception for
  `matchit` 0.8.4 only". ADR 0015 (branch `fogon/FOGO-85`, Consequences) names `matchit` 0.8.4 as
  `MIT AND BSD-3-Clause` and the gate rejection it causes.
- Breadth: per-crate exception, same form as `subtle` and `encoding_rs`. BSD-3-Clause is not added to the
  global `allow`. Matches the scope and non-goals.
- The PR title and body name only FOGO-87, as required.

## Scanner results (CI, head `cad9f6c`)

| Check | Run | Outcome |
|---|---|---|
| gitleaks | security 47723504164 | pass |
| semgrep (`p/default`) | security 47723504164 | pass |
| trivy | security 47723504164 | pass |
| deny (`cargo deny check`) | ci 47723504080 | pass |
| lint, test, coverage, architecture | ci 47723504080 | pass |

No high or critical findings.

## Findings

- **F1 (non-blocking):** `deny.toml:29`. The exception is keyed by crate name only, so any future `matchit`
  version is also allowed, while the human approved 0.8.4. Same form as the existing exceptions, and a
  future version keeps a permissive license, so the risk is low. Hardening: when `axum` lands, consider
  pinning (`crate = "matchit@0.8.4"`, if the pinned cargo-deny version supports it) or recheck the
  license when `matchit` is bumped.

Note: until `axum` is in `Cargo.lock`, `cargo deny` warns that the exception is unmatched. This is expected
and does not fail the gate.
