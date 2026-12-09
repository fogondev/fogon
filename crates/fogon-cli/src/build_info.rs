//! What this `fogon` was built from (D85): the recipe of every run names the commit.

/// The commit the binary was built from (`unknown` when the build had no git).
pub(crate) const COMMIT: &str = env!("FOGON_BUILD_COMMIT");

/// The crate's version.
pub(crate) const PKG_VERSION: &str = env!("CARGO_PKG_VERSION");

/// What `fogon --version` prints after the name: `0.1.0 (0c1e2f3)`.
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
