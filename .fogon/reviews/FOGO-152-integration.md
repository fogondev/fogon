# FOGO-152 integration report (DevOps)

Branch `fogon/FOGO-152`, PR #131, checked at `ac41885`.

## Environment

The project has no `docker compose` environment for the desktop app; the integration gate is CI plus the local gate checks.

## Commands and results

- `make scripts` (unit tests of `scripts/` and `scripts/desktop`, then `scripts/desktop/gate_checks.py`): ok, "desktop gate checks (a)-(e): ok".
- `cargo deny --config deny.toml check licenses bans sources` in `apps/desktop/src-tauri`: bans ok, licenses ok, sources ok.
- `pnpm install --ignore-scripts --ignore-pnpmfile` with `minimumReleaseAge: 10080`: 204 packages, no errors (lockfile `516b118`).
- `gh pr checks 131` on `ac41885`: all 17 checks pass (`crate`, `coverage`, `test`, `lint`, `deny`, `gate`, `architecture`, `biome-rules`, `web-bundle`, `web-e2e`, `web-licenses`, `web-lint`, `web-test`, `semgrep`, `gitleaks`, `trivy`, `changes`). Runs 48155356623, 48155356360, 48155356476.

## Failures found earlier and fixed on the branch (`ac41885`)

- `crate` (run 48148781636): `cargo deny check --config deny.toml` fails with `unexpected argument '--config' found` on cargo-deny 0.22.3. Fixed to `cargo deny --config deny.toml check` in `.github/workflows/desktop.yml`.
- `cargo deny` licenses: `foldhash 0.2.0` (`Zlib`). Exception added to `apps/desktop/src-tauri/deny.toml` and `scripts/desktop/gate-policy.json` (approved by the human, D39).
- `web-licenses` (run 48148781636): the two fontsource fonts (`OFL-1.1`). The exceptions in `scripts/desktop/license-policy.json` were pinned to 5.3.1 and the pins were lowered to 5.3.0, so the version regexes now say 5.3.0 (and the unit test fixture too).

## Non-blocking finding

- F1 (non-blocking): `packages/ui-tokens/package.json` `generate` runs `node scripts/generate.mjs`, a file that does not exist; the generator is `src/generate.ts`. CI does not run it (`pnpm run generate` in the workflow is the root script), so nothing fails. It should become `node src/generate.ts`. Neither the Developer nor DevOps can edit `package.json` files today.
