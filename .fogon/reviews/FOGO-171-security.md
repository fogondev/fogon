# FOGO-171 security review (DX1: CI and gates for the desktop app)

- PR: fogondev/fogon#123, head `5cdc874971cd95c743fb4a28729a023a43df7f12`, base `develop`
- Gate: security_review, pass 1. Kind: infrastructure (no QA report, by design).
- Baseline: spec `.fogon/specs/FOGO-151.md` rev 3 ("Gate ownership", DX-AC1 to DX-AC6), ADR 0018, `.fogon/reviews/FOGO-151-design.md` (F1, N6, N7).
- **Verdict: rejected** (5 blocking, 4 non-blocking).

## Scanner results (CI, head 5cdc874)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 48111974390 | pass |
| semgrep (`p/default`) | 48111974390 | pass |
| trivy | 48111974390 | pass |

No high or critical result to explain. The new `desktop` jobs (run 48111974357) all report `skipping`: nothing in this PR is exercised by CI.

## Context

The PR was built against the pre-review scope: the Architect's note widening DX1 (CISO F1, N6, N7) was posted two minutes before the handoff, and the handoff's own "Contract for A1" leaves `pnpm-workspace.yaml`, the root `package.json` and `biome.json` to A1. That is exactly what F1 forbids: the author of an app part must not write its own gates.

## Blocking findings

### B1. Gate files not written (DX-AC1, F1)
- **Where:** repository root; PR description "Contract for A1".
- **Issue:** `biome.json`, `pnpm-workspace.yaml` (`apps/*`, `packages/*`, `onlyBuiltDependencies: []`, `strictDepBuilds: true`, `minimumReleaseAge: 1440`) and the root `package.json` (`private`, `packageManager` with hash, workspace scripts) are absent; the PR hands them to A1. `apps/desktop/src-tauri/deny.toml` is written as `scripts/desktop-deny.toml` instead.
- **Impact:** A1's author would write the lint rules, the lifecycle-script block and the release-age delay that are supposed to constrain A1. F1's control does not exist.
- **Fix:** DevOps writes all four files in this PR. For `deny.toml`: either put it at `apps/desktop/src-tauri/deny.toml` as the spec says (the guard question is the human's, see spec "Gate ownership" last paragraph), or keep it under `scripts/desktop/` and ask the Architect to amend the spec and DX-AC1 so the two agree; do not diverge silently.

### B2. Gate checks (a), (c), (d), (e) missing; (b), (f) not in `scripts/desktop/` (DX-AC3)
- **Where:** `scripts/` (no `scripts/desktop/` directory).
- **Issue:** no check of the pnpm settings (a); no check of the CSP string, `withGlobalTauri`, release `devtools`, `dangerousDisableAssetCspModification` or the exact capability list (c); no banned Tauri plugin check (d); no `rehype-raw` / `dangerouslySetInnerHTML` / `innerHTML` / `outerHTML` / `insertAdjacentHTML` check outside `packages/brand` (e). The expected CSP, capability list and banned plugin list are not in the repository. The checks do not run as one required check and do not print "no app yet".
- **Impact:** these were the controls that do not depend on `biome.json` or on the app's own tests; without them the CSP, capability set and plugin ban rest only on A-part tests the A-part author writes.
- **Fix:** implement (a) to (f) under `scripts/desktop/`, run as one required job (e.g. `web-gates`) that runs on every PR (not behind the `changes` filter, it is cheap) and reports "no app yet" before `apps/desktop/` exists.

### B3. No failing fixtures; no Biome fixture test (DX-AC2, DX-AC3)
- **Where:** `scripts/test_*.py`.
- **Issue:** DX-AC3 lists twelve fixtures that must fail with a message naming the rule (loosened `minimumReleaseAge`, non-empty `onlyBuiltDependencies`, `^1.0.0`, CSP with one more source, `withGlobalTauri: true`, extra capability, `tauri-plugin-shell`, `tauri-plugin-log`, `rehype-raw`, `innerHTML` in `packages/chat-ui`, dev-only license in prod, unlisted license in either tree). Only the pins and license unit tests exist. DX-AC2's Biome fixture test (`dangerouslySetInnerHTML` outside `packages/brand`, `console.log` outside tests, icon-only button without label, upward package import) is absent.
- **Fix:** add the fixtures and the Biome fixture test under `scripts/desktop/`, run them in CI (`make scripts` or the gate job), so a weakened check fails its own test.

### B4. `pnpm audit --audit-level critical` over the whole tree missing; filter skips gate paths (DX-AC4, N6)
- **Where:** `.github/workflows/desktop.yml` job `web-licenses`, job `changes` (regex line in `detect`).
- **Issue:** only `pnpm audit --prod --audit-level high` runs; the whole-tree critical audit of N6 is absent. The `changes` regex does not match `scripts/desktop/**` (it matches only `scripts/(npm_|check_npm_|npm-|desktop-)`), so once B2 lands a PR that edits a gate check or an allow-list skips every desktop job, and a skipped required check passes.
- **Fix:** add `pnpm audit --audit-level critical`; make the filter cover every DX-AC4 path including `scripts/desktop/**`, or drop the filter for the gate job (B2).

### B5. License gate accepts a disallowed license in a compound expression
- **Where:** `scripts/npm_license_gate.py`, `split_expression` / `license_ok`.
- **Issue:** the parser splits on the first operator it finds after stripping only the outer parentheses. `(MIT OR Apache-2.0) AND GPL-3.0` contains " OR ", splits into `MIT` and `Apache-2.0) AND GPL-3.0`; `MIT` is allowed, so `any()` passes and the GPL obligation is accepted in the production tree. `MIT AND GPL-3.0 OR X` likewise.
- **Impact:** a package with a copyleft AND clause passes the production gate (spec "Dependency policy", check (f)).
- **Fix:** parse SPDX properly (precedence: AND binds tighter than OR, nested parentheses) or fail closed on any expression that mixes operators or nests parentheses; add fixtures for both cases.

## Non-blocking findings

- **N1. `catalog:` accepted as an exact pin** (`scripts/check_npm_pins.py`, `bad_pins`). A `catalog:` reference resolves to a range kept in `pnpm-workspace.yaml`. Either reject `catalog:` or have check (a)/(b) validate the catalog entries as exact too. Also check `peerDependencies`/`overrides`/`pnpm.overrides` if the spec's "every dependency" is meant literally; `pnpm.overrides` can redirect a dependency to `git:`/`file:`.
- **N2. Node `24` floating** in every `setup-node` step. Pin the exact version (or `.node-version` written by DevOps) like the other toolchains.
- **N3. Dependabot cooldown 7 days** satisfies DX-AC6 (at least 1 day). Fine; noted only because it differs from `minimumReleaseAge: 1440`.
- **N4. The workflow is editable by the PR it gates.** `pull_request` runs the PR's own `desktop.yml`, so an app part that edits it can drop a check. That is inherent; confirm `.github/**` stays outside the Developer's write list and is in the human's review of PRs touching gate files (spec "Gate ownership" last paragraph).

## Checked and fine

- DX-AC5: `pull_request` and `push` only, no `pull_request_target`; top-level `permissions: contents: read`; no `secrets.` reference; every action pinned by 40-char SHA; Playwright browsers installed through `pnpm --filter desktop exec playwright install` (the locked `@playwright/test`); `e2e-screenshots` is the only artifact.
- Install is `--frozen-lockfile --ignore-scripts` in every job.
- `scripts/desktop-deny.toml` exceptions match ADR 0018 (five MPL-2.0 crates, `target-lexicon` LLVM-exception), per crate, no global allow; sources restricted to crates.io.
- `npm-license-policy.json` exceptions are per package and per version, dev exceptions do not leak into prod (tested).
- DX-AC6: Dependabot covers npm `/` and cargo `/apps/desktop/src-tauri`.

## Re-review

On the next pass I will run through each DX-AC line by line against the code path, require the gate job to show "no app yet" in CI on this PR, and check each failing fixture actually fails in CI output.
