# FOGO-189 security review

- PR: fogondev/fogon#159, head `bfebd6dd70412d8775241da8e8208069e874a75e`, base `develop`
- Kind: infrastructure (no integration gate; required checks verified here)
- Result: **approved**, 0 blocking, 4 non-blocking

## Required checks on the reviewed head

`gh pr checks 159 --required`: all 16 required checks pass. All three runs are on head `bfebd6d`:

| Workflow | Run | Outcome |
|---|---|---|
| security (gitleaks, semgrep `p/default`, trivy) | 48293960081 | success: gitleaks pass, semgrep pass, trivy pass |
| ci (architecture, coverage, deny, lint incl. machete, test) | 48293960230 | success |
| desktop (gate, crate, web-lint incl. generate, web-test, web-e2e, web-bundle, web-licenses incl. `pnpm audit`, biome-rules) | 48293960263 | success |

No scanner flagged anything, so there was nothing to triage as a false positive.

## Acceptance criteria

| Criterion | Evidence |
|---|---|
| CI green (frozen install, license gate, `pnpm audit`, cargo deny) | Runs above; `crate` runs clippy/nextest with `--locked` and `cargo deny --config deny.toml check` on `src-tauri` |
| Developer can add code in `packages/fogond-client` and `src-tauri` without gate files | Package registered in `pnpm-lock.yaml` (workspace glob `packages/*` already covers it), `sysinfo` is locked, `openapi-typescript` locked |
| PR title and body name only FOGO-189 | Title and body name only FOGO-189 (code comments cite FOGO-151/156, which is outside this criterion) |

## Diff review

- `pnpm-lock.yaml`: 29 new packages, all registry with integrity hashes; no tarball or git sources; no `requiresBuild`.
  `pnpm-workspace.yaml` is unchanged: `onlyBuiltDependencies: []`, `strictDepBuilds`, `blockExoticSubdeps`,
  `trustPolicy: no-downgrade`, `minimumReleaseAge: 10080` stay as they were. CI installs with `--ignore-scripts
  --ignore-pnpmfile`.
- `packages/fogond-client/package.json`: exact versions, dev dependencies only. `typescript` 5.9.3 pinned in this
  package only (openapi-typescript 7.13 needs the TS 5 API); the human accepted it. Acceptable: dev-only and the
  package has no runtime code yet.
- `generate` script: fixed paths (`../../.fogon/contracts/fogond.yaml` to `src/generated/fogond.ts`), no shell
  interpolation of input.
- `apps/desktop/src-tauri/Cargo.toml`: `sysinfo = "=0.40.5"`, `default-features = false`, `features = ["system"]`,
  the minimum surface for the N5 process check (spec FOGO-151 line 418, ADR 0018). New transitive crates
  `ntapi`, `objc2-io-kit` (and existing `windows`, `libc`, `memchr`); `cargo deny` passes unchanged.
- `.fogon/contracts/fogond.yaml`: only quotes one description; text identical, no semantic change.
- No change to any gate file (`Makefile`, `deny.toml`, `.github/`, `scripts/`, `pnpm-workspace.yaml`).

## Findings

### N1 (non-blocking): the "generated files are up to date" check passes vacuously and misses untracked files

`.github/workflows/desktop.yml:108-111` runs `pnpm run generate` then `git diff --exit-code -- packages/fogond-client/src/generated`.
`git diff` ignores untracked files: today nothing is committed there, so the check passes whatever is generated, and
after A4 a deleted or newly added generated file still passes. Spec FOGO-151 line 85-86 says the types are checked in
and CI fails on a diff. Fix (DevOps, pre-existing from DX1): `git status --porcelain -- packages/fogond-client/src/generated`
must be empty, or `git add -N` before the diff. I will check at A4's security review that the generated types are
committed and that this check would fail on drift.

### N2 (non-blocking): the cargo-machete exception for `sysinfo` must be removed by A4

`apps/desktop/src-tauri/Cargo.toml:39-41`. The removal is only in a code comment, not in FOGO-156's scope. I will check
it at A4's security review.

### N3 (non-blocking): unrelated lockfile re-resolution

`apps/desktop/src-tauri/Cargo.lock:574`: `cssparser-macros` now resolves to `syn 3.0.10` instead of `2.0.119`. It is
accepted by `cargo clippy/nextest --locked` and `cargo deny` in CI, so it is a valid resolution, but it is not
explained in the PR. Note for the human reviewing the lockfile.

### N4 (non-blocking): PR body and draft state are stale

The PR body still says `sysinfo` is not done and `generate` fails, and the PR is a draft. Update the body (and mark it
ready) before the human merges, so the record matches the head.
