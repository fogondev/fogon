# FOGO-35 integration report

Branch `fogon/FOGO-35`, PR #16, commit 20097a7. Result: **rejected**.

The project has no docker compose environment (Rust workspace); the integration environment is `make check` plus CI.

## Local
- `make check` (fmt, lint, test, coverage, deny, machete, typos, arch, docs, scripts): green on macOS.

## CI (PR #16)
- pass: lint, architecture, deny, gitleaks, semgrep, trivy.
- **fail: test, coverage** (Linux runner).

## Failure
`guard::protected::tests::glob_expansion_checks_symlinks_and_respects_the_cap`
(`crates/fogon-claude-code/src/guard/protected.rs:769`):

    left: Some("reading credentials")
    right: Some("command too complex to check")

With `Protected::with_cap(&c, 1)` and `<work>/*/*`, the expansion visits `work/link` (symlink to `.ssh`) or
`work/real` depending on directory order. On the CI filesystem the symlink is visited first and is refused as
credentials before the cap is reached. Passing locally depends on `readdir` order: the test is order-dependent
(flaky), so it is a rejection, not a retry.

Fix expected: make the cap case independent of directory order (e.g. use a separate tree without the symlink for
the cap assertion), and keep the symlink assertions separate. Check the production behavior too: if both a cap
overflow and a protected hit are possible, either refusal is fail-closed, but the test must not assume which.
