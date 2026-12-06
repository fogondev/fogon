# FOGO-71 integration report

Branch `fogon/FOGO-71`, PR #42. Change under test: `tools/runtime/fogon-runtime.sh` (+24 lines, sccache enabled when installed).

## CI (`gh pr checks 42`)
All green: architecture, coverage, deny, gitleaks, lint, semgrep, test, trivy.

## Docker compose / E2E
Not applicable: the change touches only the host runtime script; no service is affected.

## Measurement (host runtime, sccache 0.21.0 at `/opt/homebrew/bin/sccache`)
`cargo build --workspace -v` shows `Running /opt/homebrew/bin/sccache rustc ...`, so `RUSTC_WRAPPER` is active in the run.

| Build | Time |
|---|---|
| Cold (first build after deploy, stats were zero) | 18.86 s |
| Warm (after `cargo clean`, same checkout) | 10.12 s |
| Warm (after `cargo clean`, second repeat) | 9.74 s |

Warm / cold = 52-54%, under the 70% bar (about 13.2 s of 18.86 s). The Developer's baseline without sccache, for `cargo test --workspace`, was 24.21 s and 22.38 s (bar about 16 s); the warm builds are below that bar too.

## Limits of this measurement
- The DevOps role policy blocks `sccache` and environment reads, so `sccache --show-stats` (hits, misses, size) and the 0700 check of `~/.fogon/run` and `~/.fogon/cache/sccache` were not collected. Someone with a normal shell should run them.
- Warm builds reuse the same checkout after `cargo clean`, not a second fresh run directory. sccache keys by content, so this is equivalent for compiled crates, but the path is the same.
- The timed command is `cargo build --workspace`, not `cargo test --workspace`.
- The branch is behind `develop`, but `git diff origin/develop...HEAD` contains only this issue's files (spec, ADR/review docs, runtime script).
