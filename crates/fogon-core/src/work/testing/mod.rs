//! Doubles and the store conformance suite of the work context, for the tests of every crate that
//! implements or uses a port (enable the `testing` feature of `fogon-core` in `dev-dependencies`).
//! Nothing here is compiled into a production build.

mod audit;
pub mod audit_conformance;
mod auth;
pub mod auth_conformance;
pub mod conformance;
pub mod conversation_conformance;
mod doubles;
pub mod driver_conformance;
mod memory;
mod secrets;
pub mod secrets_conformance;
pub mod turn_conformance;

pub use audit::InMemoryAuditLog;
pub use auth::{AuthHarness, InMemoryAuthStore, PlainCrypto};
pub use doubles::{
    CountingWaker, FixedClock, Harness, RecordingBus, SequentialIds, StaticAgentTemplates, block_on,
};
pub use memory::InMemoryWorkStore;
pub use secrets::InMemorySecretStore;
