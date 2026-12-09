# FOGO-152 QA report

- Head: a9c24d7995bad6c88fa8e0ea964350972bfd75c0 (pull request #131) · Base: develop b2759d6394db48bddaee244110a9cfa3e4d20a71
- Environment: macOS (Darwin 25.2.0), agents' user. The runner was not used: the pull request changes no `fogon` CLI command (see "Before and after").
- Budget: 0 exploratory scenarios (desktop app, no CLI surface; the sandbox cannot launch a GUI)

## Acceptance criteria

| AC | Result | Evidence |
| --- | --- | --- |
| 1 | PASS (CI) | `lint`, `web-lint`, `web-test`, `web-bundle`, `gate`, `biome-rules`, `crate`: runs 48156302737 and 48156302959, all pass at a9c24d7 |
| 2 | PASS (CI) | `web-test` (tokens test compares the checked-in `tokens.css` with a fresh generation), run 48156302959 |
| 2b | PASS (CI) | `web-test`, run 48156302959 |
| 2c | PASS (CI) | `web-test` (theme tests), run 48156302959 |
| 2g | PASS | `git diff origin/develop...HEAD -- docs/DESIGN.md`: one added line, the D79 row |
| 3 | PASS | read `tauri.conf.json`: CSP equals the spec string; `withGlobalTauri` false; `capabilities/main.json` has exactly the 11 spec permissions, no `core:default`; no fs/shell/http/process/updater/log plugin in `Cargo.toml`. Also `web-test` (`tauri-config.test.ts`) |
| 4 | PASS (CI) | `crate`, run 48156302959 (tests in `src-tauri/src/navigation.rs`: allows app origins, refuses `example.com`, `file:///etc/passwd`, `http://127.0.0.1:1/`) |
| 5 | PASS (CI) | `web-test` (`app.test.tsx`), run 48156302959 |
| 6 | PASS (CI) | `web-test`, `web-bundle` and `web-e2e` (gallery spec), run 48156302959 |
| 7 | PASS (CI) | `web-e2e` (no request outside localhost:1420 / 127.0.0.1), `web-test` (`@font-face` static check), run 48156302959 |

`test` and `coverage` (run 48156302737) also pass.

## Before and after
No `fogon` CLI command is touched, so no committed scenario of `qa/scenarios/` applies. No difference.

`qa/scenarios/**` and `qa/seeds/**`: no change by the pull request.

## Reproduced bugs
None named in the issue.

## Exploratory
Not run: the change is a desktop shell with no CLI surface, and the sandbox cannot open a GUI. Not tried: a built `tauri build --debug` app on this machine.

## Repository hygiene
No generated or binary artifacts. Added binary: `apps/desktop/src-tauri/icons/icon.png` (the app icon, required by the bundle config). `apps/desktop/src-tauri/Cargo.lock` is the app's own workspace lockfile.

Note for the CISO: the branch changes gate files (`apps/desktop/src-tauri/deny.toml`, `scripts/desktop/*.json`, `test_npm_license_gate.py`, `.github/workflows/desktop.yml`) in commit ac41885 by DevOps, adding the Zlib and OFL-1.1 exceptions approved by the human (D39). Not a QA matter.

## Findings
### F1 (minor): `generate` script points to a missing file
`packages/ui-tokens/package.json`, script `generate`: `node scripts/generate.mjs`, but the generator is `src/generate.ts` (the test message says `node src/generate.ts`). No check runs it. Already reported by DevOps. Fix: `node src/generate.ts`. Regression test requested: none needed beyond running the script once in CI.
