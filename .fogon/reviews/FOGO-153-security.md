# FOGO-153 security review (CISO)

PR #134, head `902744a` (last code commit `7e82f2a`), base `develop`. Threat model: `.fogon/reviews/FOGO-151-design.md`.

**Verdict: approved.** No blocking findings.

## Scanners (CI, `security` workflow, run 48167563710 on `902744a`)

| Scanner | Job | Outcome |
| --- | --- | --- |
| gitleaks | 147836443542 | pass |
| semgrep (`p/default`) | 147836442793 | pass |
| trivy | 147836443304 | pass |

Other checks on `902744a`: architecture, biome-rules, deny, lint, web-lint, web-test, web-bundle, web-licenses
passed. `test`, `coverage` and `web-e2e` were still pending; they also passed on `7e82f2a` (the only later commit adds
the integration report), and this part changes no Rust code and no app code.

## What the part is

Docs (`design/ui-design.md`, `NOTICE`) and a private dev-only package `packages/design-rules`: six source-scan rules
as Vitest tests and a bundle-size measurer run after the build. Nothing ships in the app; no runtime input, no network,
no secrets, no DOM.

## Manual review against the threat model

| Area | Check | Result |
| --- | --- | --- |
| Dependencies | `package.json` adds only `typescript` 7.0.2 and `vitest` 5.1.2, exact pins, versions already in the lockfile; the 9-line lockfile change is the importer entry only. No `@types/node` (a local `node-shim.d.ts` instead) | ok |
| Gate files (FOGO-151 N9) | No change to `biome.json`, `pnpm-workspace.yaml`, root `package.json`, `scripts/`, `.github/` or `apps/` | ok |
| File access | `scan.ts` reads `apps/desktop/src` and `packages/*/src` under the repo root found from its own location; `bundle-size.ts` reads `apps/desktop/dist` and files named by the built `index.html`; remote URLs skipped. Read-only, inputs are the repo's own source and build | ok |
| Secrets / leaks | None in the diff (gitleaks clean); the guide holds only the Rakazo and Apache license URLs | ok |
| License | Apache-2.0 notice, source commit and changes list in the guide header and `NOTICE`; holder wording confirmed by the human against Rakazo's `LICENSE`/`NOTICE` at `3f3965c` (closes QA F1) | ok |

## Non-blocking findings

- **N1. The bundle check passes on an empty startup set.** `packages/design-rules/src/bundle-size.ts:21`
  (`startupPaths`) returns no paths if a future Vite `index.html` format stops matching the tag regexes, and
  `judge` then reports 0 KB as ok. Fail closed: treat an empty startup set (or no entry `<script>`) as a failure.
- **N2. The budget and its pin share one author.** `bundle-size.budget.json` and the test that pins it at 350 sit in
  the Developer's package, and CI reaches the measurer through the package's own `bundle-size` script
  (root `package.json:12` → `packages/design-rules/package.json`). This is FOGO-151 N9, still open until the human
  decides on `deny_write`; the budget is a performance gate, not a security one, so human review of each PR is enough.
  The spec's rule "raising the budget needs a line in the PR" is the control.
- **N3. The source walker swallows a missing root.** `scan.ts` `readSourceTree` ignores any error on a root,
  including `apps/desktop/src`; `scan.test.ts` asserts `apps/desktop/src/main.tsx` is read, which covers the main
  case. Hygiene only.

## Carried items

- FOGO-151 N10 (computed `innerHTML` access) belongs to A7, A8 and A12, not this part; AC31's design-rules test is
  not in this part's scope (AC2d–AC2f only), and DX1's gate check (e) is the control.
