# FOGO-171 security review (DX1: CI and gates for the desktop app)

# Pass 3 (head `7353650`)

- **Verdict: approved.** 0 blocking findings, 5 non-blocking. Reject counter stays at 2.

## Scanner results (CI, head 7353650)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 48133682088 | pass |
| semgrep (`p/default`) | 48133682088 | pass |
| trivy | 48133682088 | pass |

`gate` (71 fixtures) and `biome-rules` pass (run 48133682044); `web-*` and `crate` are skipped ("no app yet").

## Pass-2 findings

| Id | Status |
| --- | --- |
| B6 | Fixed. Check (c) now fails on any `tauri.<x>.conf.json[5]` or `Tauri.toml` in the crate root, on any capability file other than a top-level `capabilities/*.json` (recursive scan), on non-empty inline `app.security.capabilities`, and on `capabilities_path_pattern` in any `.rs`. It looks for `devtools` in every `Cargo.toml` of the crate. Each case has a fixture. |
| B7 | Fixed. (d) matches the banned names anywhere in every `Cargo.toml` and `Cargo.lock` of the crate, with boundaries that exclude lookalikes (fixture), and `@tauri-apps/plugin-*` in `pnpm-lock.yaml`. (e) exempts `packages/brand` by path parts (fixture with `packages/brand-kit`). |
| B8 | Fixed. `--ignore-pnpmfile` is on all six `pnpm install` runs. Check (a) fails on any `.pnpmfile.*`, `pnpmfile.*`, `.npmrc` or nested `pnpm-workspace.yaml`. `pnpm-workspace.yaml` only accepts listed keys, each once: quoted, flow, `?` and `<<` keys land in the not-allowed set. |
| N5 | Fixed. `deny.toml` is read with a strict TOML reader that fails closed. Only the listed sections and keys are accepted; `licenses.clarify`, `bans.skip` and `advisories.ignore` entries fail. Exceptions are compared as a set, and `confidence-threshold` must be at least 0.9. |
| N6, N7, N8 | Open, not DevOps' to fix in this PR; restated below. |

## Non-blocking findings

- **N6 (carried).** The Chief of Staff confirms whether the guard matches the Developer `deny_write` pattern `package.json` at any depth. If it does, A1 cannot write `apps/desktop/package.json`. Ask the human, too, for `.pnpmfile.*` and `**/.npmrc` in the Developer `deny_write`. Check (a) already fails on them in CI, so this is defense in depth.
- **N7 (carried).** `.gitignore` lacks `node_modules/`.
- **N8 (carried).** Biome 2.6.9 against ADR 0018's 2.6.10 (seven-day rule); note it in the ADR.
- **N9. Tauri config and capabilities can still come from Rust code or the CLI.** Three routes: `tauri::generate_context!("other.json")` with a custom path; `Manager::add_capability` at runtime; and `tauri build --config <file>` or `TAURI_CONFIG` in a package script. Check (c) cannot see any of them. They are app code, so each app part's security review checks them (I will). Cheap hardening for a later DevOps change: fail on `generate_context!(` with an argument, on `add_capability`, and on `--config`/`-c`/`TAURI_CONFIG` in any `package.json` script.
- **N10. DevOps' lockfile run reads the branch before CI does.** Under D80, DevOps runs `pnpm install --ignore-scripts --ignore-pnpmfile` on an app part's branch. An `.npmrc` there (for example `registry=`) still applies to that run, and CI's check (a) only sees the file afterwards. Hardening: DevOps runs `python3 scripts/desktop/gate_checks.py` (or at least the (a) file scan) on the branch first and refuses to install when it fails.

## Checked and fine (pass 3)

DX-AC1 to DX-AC6 hold against the code. One exception: making the checks required on `develop` and `master` (DX-AC4) is the human's repository setting after merge: `gate`, `biome-rules`, `web-lint`, `web-test`, `web-bundle`, `web-e2e`, `web-licenses`, `crate` (workflow `desktop`). The `web-*` and `crate` jobs have not run against app code yet. The first real run is A1's PR (FOGO-152), and its security review checks that they ran, not skipped.

---

# Pass 2 (head `0e2aa81d801a35c261caf0d704fbed7450777ee4`)

- **Verdict: rejected** (3 blocking, 4 non-blocking). Reject counter 2 of 3.
- Decisions since pass 1: D80 (DevOps writes the five gate files; same five in the Developer's `deny_write`), `minimumReleaseAge` 10080 (Andrew, amends D79), DevOps generates `pnpm-lock.yaml`, Biome pinned to 2.6.9 under the seven-day rule.

## Scanner results (CI, head 0e2aa81)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 48131824041 | pass |
| semgrep (`p/default`) | 48131824041 | pass (the three `pnpm-workspace.yaml` findings of run 48126026754 are fixed, no `nosemgrep`) |
| trivy | 48131824041 | pass |

`gate` and `biome-rules` (run 48131824030) pass and print "no app yet"; `web-*` and `crate` are skipped.

## Pass-1 findings

| Id | Status |
| --- | --- |
| B1 gate files | Fixed: `biome.json`, `pnpm-workspace.yaml`, root `package.json` (private, `packageManager` with sha512), `apps/desktop/src-tauri/deny.toml` at the spec path with exactly the ADR 0018 exceptions; lockfile committed. |
| B2 checks (a)-(f) | Written and run unfiltered in `gate`, but (c), (d) and (e) can be sidestepped: see B6, B7. |
| B3 fixtures | Fixed: DX-AC3's twelve fixtures plus more; Biome fixture job (DX-AC2). Biome has no accessible-name rule for icon components; covered by the app's AC9, accepted. |
| B4 audit, filter | Fixed: `pnpm audit --audit-level critical`; filter covers `scripts/desktop/`, `.github/`, `Makefile`. |
| B5 SPDX | Fixed: recursive-descent parser, AND before OR, nesting, WITH, fails closed. |
| N1, N2, N4 | Fixed (`catalog:`, overrides and `pnpm.*` refused; Node 24.11.0; `.github/**` is in the Developer's `deny_write`). |

## Blocking findings

### B6. Check (c) misses the other places Tauri reads config and capabilities from
- **Where:** `scripts/desktop/gate_checks.py`, `check_tauri_config`.
- **Issue:** it reads only `tauri.conf.json` and `capabilities/*.json`. Tauri also merges platform files over it (`tauri.macos.conf.json`, `tauri.linux.conf.json`, `tauri.windows.conf.json`, and `.json5` / `Tauri.toml` variants), loads TOML capability files and nested capability directories, and accepts inline capabilities in `app.security.capabilities` of `tauri.conf.json`. All of these files are writable by the app parts.
- **Impact:** an app part adds `tauri.macos.conf.json` with a looser CSP, `withGlobalTauri: true` or `devtools`, or `capabilities/extra.toml` with `core:webview:allow-create-webview-window`, and check (c) still passes. The app ships on macOS. The exact-CSP and exact-capability controls of the spec ("The Tauri side", N8) do not hold.
- **Fix:** fail on any `tauri.*.conf.json*`, `tauri.conf.json5` or `Tauri.toml` (or apply the same assertions to each one), on any capability file that is not `capabilities/*.json` (recursive, any suffix), and on a non-empty inline `app.security.capabilities`. Add a fixture for each.

### B7. Checks (d) and (e) bypassed by a renamed crate and a lookalike package path
- **Where:** `check_banned_plugins` (Cargo regexes); `check_raw_html` (`rel.startswith(exempt)`).
- **Issue:** (d) matches only a dependency key named `tauri-plugin-<x>`; `files = { package = "tauri-plugin-fs", version = "…" }` passes. (e) exempts any path starting with `packages/brand`, so `packages/brand-kit/src/x.tsx` and `packages/brandx/…` may use `innerHTML`.
- **Impact:** a banned plugin (fs, shell, http, process, updater, log) gets into the app, or a raw-HTML sink sits outside `packages/brand`, with the gates green.
- **Fix:** (d) also reads `apps/desktop/src-tauri/Cargo.lock` and fails on any `name = "tauri-plugin-<banned>"` (catches renames and transitive pulls), plus `package = "tauri-plugin-<banned>"` in `Cargo.toml`. (e) exempts `packages/brand/` with the trailing slash (match path parts, not a string prefix). Fixtures for both.

### B8. A pnpmfile runs code on every install, scripts blocked or not
- **Where:** `.github/workflows/desktop.yml` (every `pnpm install --frozen-lockfile --ignore-scripts`); check (a); the D80 procedure where DevOps runs `pnpm install` to update the lockfile for an app part.
- **Issue:** pnpm loads `.pnpmfile.cjs` at the workspace root (or the file named by `pnpmfile` / `global-pnpmfile` in an `.npmrc`) and runs it on install, whether or not `--ignore-scripts` is set or `onlyBuiltDependencies` is empty. Neither `.pnpmfile.*` nor `.npmrc` is in the Developer's `deny_write`, and check (a) does not look for them.
- **Impact:** (1) in CI, an app part's pnpmfile can rewrite `node_modules` (for example the `biome` binary, or package manifests that `pnpm licenses` reads) and turn `biome ci`, the Biome fixtures and the license gate green. This is the F1 bypass, done by an install hook instead of by editing a gate file. (2) On the host, when DevOps runs `pnpm install` on an app part's branch to regenerate `pnpm-lock.yaml` (D80), the part's code runs as DevOps, which can write every gate file.
- **Fix:** add `--ignore-pnpmfile` to every `pnpm install` in CI and to DevOps' lockfile procedure. Gate check (a) fails on any `.pnpmfile.*` and any `.npmrc` in the repository (or on `.npmrc` keys other than an allow-list), on `pnpmfile`/`globalPnpmfile` in `pnpm-workspace.yaml`, with fixtures. Ask the human, through the Chief of Staff, to add `.pnpmfile.*` and `**/.npmrc` to the Developer's `deny_write` and DevOps' write list. This is a `roles/` change (D46), so it is not blocking for this PR; the CI and check (a) changes are.

## Non-blocking findings

- **N5. `deny.toml` parsing is order-dependent.** `check_gate_files` matches only `{ allow = [..one..], crate = ".." }`; an exception written `{ crate = "x", allow = ["GPL-3.0"] }` or a `[[licenses.clarify]]` entry is not seen. The file is now in the Developer's `deny_write` (D80), so this is hardening: parse it with `tomllib`. The same goes for `pnpm-workspace.yaml`, which is read with regexes.
- **N6. The `deny_write` pattern `package.json` (PR #127).** If the guard matches it at any depth, A1 cannot write `apps/desktop/package.json`. If it matches the root only, that is the intent. The Chief of Staff should confirm before A1 starts. Not a weakness either way.
- **N7. `.gitignore` lacks `node_modules/`** (DevOps' own note): `git add -A` after an install would stage the tree. A1 or the human adds it.
- **N8. Biome 2.6.9, while ADR 0018 lists 2.6.10.** This is the seven-day rule working; record it in the ADR the next time it is touched.

## Checked and fine (pass 2)

DX-AC5: still met (`pull_request`/`push`, `contents: read`, no secrets, SHA-pinned actions, Node 24.11.0, Playwright from the lockfile, one artifact). DX-AC6: npm and the desktop cargo workspace, cooldown 7 days, which is at least the new 7-day release age. The `gate` job is unfiltered. "No app yet" cannot be faked by deleting a single file (`app_exists` walks `apps/` and `packages/`). The root `package.json` must be private with a hashed `packageManager`. Biome's `noDangerouslySetInnerHtml` override is exactly `packages/brand/**`. The CSP in `gate-policy.json` equals the spec string. Required checks on `develop`/`master` remain the human's repository setting, after merge.

---

# Pass 1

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
