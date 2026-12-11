//! Doubles and the store conformance suite of the work context, for the tests of every crate that
//! implements or uses a port (enable the `testing` feature of `fogon-core` in `dev-dependencies`).
//! Nothing here is compiled into a production build.

pub mod conformance;
mod doubles;
mod memory;

pub use doubles::{CountingWaker, FixedClock, Harness, RecordingBus, SequentialIds, block_on};
pub use memory::InMemoryWorkStore;
