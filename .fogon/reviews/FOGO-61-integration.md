# FOGO-61 integration report (second pass)

- Branch `fogon/FOGO-61`, PR #36 (draft, base `develop`).
- Reason for the second pass: the human found six `crates/fogon-host-runtime/default_*.profraw` files in the PR.
- Developer removed them (`08fc0fc`). `git diff --name-only origin/develop...HEAD` now lists only the new crate, `Cargo.lock`, review reports and the gate changes below. `git ls-files` has no `.profraw`.
- New gate check: `scripts/check_stray_artifacts.sh`, run by `make artifacts` (part of `make check`) and by the `architecture` CI job. It fails when git tracks `.profraw`, `.profdata`, `lcov.info`, `mutants.out*`, `target/`, `.fogon/tmp/`, `.env` or `.DS_Store` files (`.env.example` allowed).
- Local: `make artifacts`, `make fmt lint test` pass.
- CI: the earlier run of the code was fully green; the run for the new commit `b54dc80` was still pending when this report was written.
- Not done: `*.profraw` in `.gitignore`. The devops role may not write `.gitignore`; asked the Chief of Staff.
- Open (not this issue): some test in `fogon-host-runtime` makes the coverage run write `.profraw` into the crate directory.
- E2E/compose: not applicable (no services).
