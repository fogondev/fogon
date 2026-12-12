//! What this `fogon` was built from.

/// What `fogon --version` prints after the name: `2026.12.0 (0c1e2f3)`.
#[allow(
    dead_code,
    reason = "main.rs wires it into `#[command(version = ...)]`"
)]
pub(crate) const VERSION: &str = concat!(
    env!("CARGO_PKG_VERSION"),
    " (",
    env!("FOGON_BUILD_COMMIT_SHORT"),
    ")"
);
