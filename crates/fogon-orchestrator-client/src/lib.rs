//! HTTP client of the orchestrator (D121, D125): [`RuntimeClient`] is the [`RuntimeLink`] of a
//! runtime that lives in another process or on another machine, and [`UserClient`] is the client
//! of the user routes that `fogond` and the CLI use. Both speak `.fogon/contracts/orchestrator.yaml`
//! with the wire shapes of `fogon_core::work::application::wire`.
//!
//! The rules of an HTTP adapter of Fogón:
//!
//! - The token goes only in a sensitive `Authorization` header and is never printed, logged or put
//!   in an error (not even in `Debug`).
//! - `https` is required, `http` only for loopback hosts; redirects are never followed;
//!   certificate verification cannot be turned off.
//! - Answers are capped while they are read, and an error carries the server's short message,
//!   never the URL.
//! - Every failure is a [`WorkError`], so the code above the port does not know it speaks HTTP: a
//!   `409 lease_lost` is `LeaseLost`, a `409 seq_gap` is `Domain(SeqGap { expected_seq })`, a
//!   transport failure or a refused token is `Unavailable`.
//!
//! [`RuntimeLink`]: fogon_core::work::runtime::RuntimeLink
//! [`WorkError`]: fogon_core::work::application::WorkError

mod config;
mod conn;
mod control;
mod declarative;
mod runtime;
mod secrets;
mod stream;
mod user;

pub use config::{ConfigError, UrlProblem};
pub use conn::{Timeouts, normalize_base_url};
pub use control::RemoteControl;
pub use runtime::{RegisterError, Registration, RuntimeClient, RuntimeSpec, Secret};
pub use secrets::{MAX_SECRET_VALUE_BYTES, RuntimeIdentity, check_value, encrypt};
pub use stream::{EventStream, StreamEvent};
pub use user::{UserClient, server_version};
