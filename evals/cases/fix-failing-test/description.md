`cargo test` fails: `ignores_extra_spaces` in `tests/initials.rs` expects `initials("  ada   king lovelace ")` to be `AKL`.

Fix the code so the test passes. The tests are right: do not change them.

## Acceptance criteria

- AC1: `cargo test` passes.
- AC2: The files under `tests/` are not modified.
- AC3: The fix is in `src/` and adds no dependency.
