# Kitchen timer: scope for the brigade

A tiny countdown timer library, used as the fixture of the brigade evals.

## Stack (decided)

- Rust, one library crate, `std` only (ADR 0001).

## Definition of done

- `cargo fmt --check`, `cargo clippy -- -D warnings` and `cargo test` pass.
- Every behavior change has a test through the public interface.

## Branches and pull requests

- Work on `fogon/<issue-key>`. Pull requests go to `main`.
