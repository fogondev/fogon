# ADR 0001: Rust workspace with ports and adapters

Status: accepted (records decisions the human already took: D30, D41, D42, D44 in `docs/DESIGN.md`)
Date: 2026-12-05
Issue: FOGO-15

## Context

The brigade workflow expects every project to have a stack ADR at `.fogon/adr/0001-*` before features are
specified. For Fogón the stack was decided by the human before the brigade started and is written in
`docs/DESIGN.md` and `.fogon/scope.md` ("already decided: no ADR needed to use it"). This ADR only gives that
decision the path the workflow looks for. It does not decide anything new.

## Options considered

None in this ADR. The options were discussed when D30, D41, D42 and D44 were taken.

## Decision

- Rust, Cargo workspace in `crates/`, toolchain pinned in `rust-toolchain.toml` (D30).
- Ports and adapters with the crate as the boundary (D42): `fogon-core` holds the domain and use cases with ports
  as traits and no I/O; one adapter crate per technology depending only on `fogon-core`; thin entry points
  (`fogon-cli`, `fogon-daemon`, `fogon-mcp`). `scripts/check_architecture.py` enforces it in CI.
- In the MVP the CLI runs the use cases in process (D41).
- Quality gates in `make check` and CI (D44).
- Production dependencies already in `[workspace.dependencies]`: `async-trait`, `thiserror`, `clap`. Any other
  production dependency needs its own ADR approved by the human (D39); the first one is ADR 0002.

## Consequences

- Future stack changes (a new runtime, framework or database) supersede this ADR with a new one.
- If the human prefers that Fogón has no stack ADR at all, this file can be deleted without affecting any spec.
