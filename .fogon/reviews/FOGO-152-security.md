# FOGO-152 security review (A1: workspace, Tauri shell, tokens and themes, navigation)

- PR: fogondev/fogon#131, head `a9c24d7995bad6c88fa8e0ea964350972bfd75c0`, base `develop`
- Gate: security_review, pass 1
- Baseline: spec `.fogon/specs/FOGO-151.md` ("The Tauri side", "Security", "Gate ownership", AC1 to AC7), ADR 0018,
  `.fogon/reviews/FOGO-151-design.md` (F1, N8, N9), `.fogon/reviews/FOGO-171-security.md` (pass 3, N7, N9),
  QA report `.fogon/reviews/FOGO-152-qa.md` (approved, imported unchanged from QA's attachment)
- **Verdict: approved.** 0 blocking findings, 3 non-blocking.

## Scanner results (CI, head a9c24d7)

| Scanner | Run | Outcome |
| --- | --- | --- |
| gitleaks | 48156302941 | pass |
| semgrep (`p/default`) | 48156302941 | pass |
| trivy | 48156302941 | pass |

No high or critical result to explain. Workflow `desktop` (run 48156302959): `gate`, `biome-rules`, `web-lint`,
`web-test`, `web-bundle`, `web-e2e`, `web-licenses` and `crate` all ran every step with success, none skipped. This
is the first run of the `web-*` and `crate` jobs against app code (FOGO-171 pass 3 asked for it). The `gate` job's
log could not be read from my sandbox; its checks run in app mode because `app_exists` returns true as soon as any
file other than the desktop `deny.toml` is under `apps/` or `packages/` (`scripts/desktop/gate_checks.py:303`).
Workflow `ci` (run 48156302737): `test`, `coverage`, `lint`, `deny`, `architecture` pass.

## What I checked against the code

| Control (spec) | Where | Result |
| --- | --- | --- |
| CSP, exact | `apps/desktop/src-tauri/tauri.conf.json` | Equals the spec string character for character. No `unsafe-eval`, no remote host |
| `withGlobalTauri: false`, no `dangerousDisableAssetCspModification` | `tauri.conf.json` | ok |
| `devtools` off in release | `src-tauri/Cargo.toml` | No `devtools` feature; Tauri enables devtools only under `debug_assertions` |
| Capabilities: exactly the 11 listed, window `main` only, no `core:default` (N8) | `capabilities/main.json` | ok; `opener:allow-open-url` scoped to `https://*` only |
| One custom command | `lib.rs`, `build.rs`, `connection.rs` | Only `fogond_connection`, a stub that answers `not_running` (the real checks are A4) |
| One window; no new windows | `lib.rs:19-25` | Window `main` built in Rust (`windows: []` in config); `on_new_window` returns `Deny` |
| Navigation guard | `navigation.rs:13-21`, `lib.rs:24` | Only `tauri://localhost` (no port), `http(s)://tauri.localhost` (no port), and `http://localhost:1420` in debug builds only. Lookalike hosts, ports, `file:`, `javascript:`, `data:`, `blob:` refused, with tests |
| Banned plugins (fs, shell, http, process, updater, log) | `Cargo.toml`, `Cargo.lock`, `apps/desktop/package.json` | None. Only `notification` and `opener`, as in the spec |
| Config or capabilities from other routes (FOGO-171 N9) | `src-tauri/src`, package scripts | `generate_context!()` with no argument; no `add_capability`; no `--config` or `TAURI_CONFIG` in any script. Better still, `default-features = false` drops `dynamic-acl`, so runtime capabilities cannot be added at all |
| Exact npm pins | `apps/desktop/package.json`, `packages/ui-tokens/package.json` | Every version exact; `workspace:*` for the internal package |
| Gate ownership (F1, design N9) | commits `516b118`, `ac41885` | Only DevOps' two commits touch DX1's gate files (lockfile; workflow line, desktop `deny.toml`, `scripts/desktop/`). The Developer's commits touch none. All commits share one Git identity, so I matched them to the handoff comments, and the Developer's guard denies those paths |
| Gallery not in release | `features.ts`, `routes.tsx` | Routes are built only under `DEV`, `MODE === "e2e"` or `VITE_FOGON_GALLERY=1`, replaced at build time. `web-bundle` checks it |
| Untrusted input on screen | `params.ts`, `routes.tsx`, `Gallery.tsx`, `RouteError.tsx` | Route parameters checked against the issue-key and `Name` patterns before rendering. `?theme` is checked by `isTheme`. `?fixture` lands only in a `data-` attribute as React text. The error boundary shows a fixed message, never the error. No DOM sink, no `fetch` |
| Storage | `packages/ui-tokens/src/theme.ts` | Stores only the theme pick (`dark`/`light`) and validates it when read |
| `.gitignore` lacks `node_modules/` (FOGO-171 N7) | `.gitignore` | Fixed in this PR |
| D79 row (AC2g) | `docs/DESIGN.md` | One added line, identical to the row in the spec |

### The three license exceptions approved by the human (D39, 2026-12-08)

- **`foldhash` 0.2.0, `Zlib`** (`apps/desktop/src-tauri/deny.toml`, `scripts/desktop/gate-policy.json`). Zlib is
  permissive, with no copyleft and no notice required in binaries. The exception is per crate, like the existing ones,
  and the set in `gate-policy.json` matches `deny.toml`, so check (c)'s set comparison still holds. `foldhash` comes in
  through `dom_query`, which is pulled by `tauri-utils` (the `html-manipulation` feature used by Tauri's code
  generation at build time) and by `wry` on Android only. Approved.
- **`@fontsource-variable/inter` and `@fontsource-variable/jetbrains-mono` 5.3.0, `OFL-1.1`**
  (`scripts/desktop/license-policy.json`). These exceptions were already on `develop` for 5.3.1. The PR only moves
  them to 5.3.0, the version the lowered pins resolve to. They are still per package and per exact version (escaped
  regex), and the unit test was updated to match. OFL allows bundling the fonts in the app. Approved.
- **The workflow line** `cargo deny --config deny.toml check` only fixes the argument order. It does not loosen the
  check: the `crate` job now actually runs `cargo deny` (advisories, bans, licenses, sources) and passes.

## Blocking findings

None.

## Non-blocking findings

- **N1. Keep `dynamic-acl` off on purpose.** `apps/desktop/src-tauri/Cargo.toml:22`: the comment says "Default
  features minus `compression`", but the list also leaves out `dynamic-acl`. That is a good thing, because it removes
  `Manager::add_capability` (FOGO-171 N9, route 2). Change the comment to say both are left out on purpose, so a later
  part does not restore the defaults. Better still, ask DevOps to have gate check (c) fail on `dynamic-acl` and on
  `default-features` not being false for `tauri`.
- **N2. `deny.toml` comment on `foldhash`'s path.** `apps/desktop/src-tauri/deny.toml:26-27` says
  "tauri-plugin-notification -> dom_query". In the lockfile, `dom_query` comes from `tauri-utils` and `wry`. Only
  accuracy; DevOps fixes it the next time it edits the file.
- **N3. `generate` script (QA F1, DevOps F1).** `packages/ui-tokens/package.json:11` runs a file that does not exist.
  This is not a security issue. It stays with whoever can edit `package.json`.

## Carried to later parts

- A4: N5 (`Debug` of the success type redacted) and the real connection-file and process checks replace the
  `connection.rs` stub. I check them at A4's security review.
- Every app part: no DX1 gate file in the Developer's commits; no `generate_context!` with an argument, no
  `add_capability`, no `--config`/`TAURI_CONFIG` in scripts; `dynamic-acl` stays off (N1).
