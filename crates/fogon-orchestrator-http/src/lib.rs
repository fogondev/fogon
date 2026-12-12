//! HTTP adapter of the orchestrator (D121, D125): serves the control plane and the auth use cases
//! as the API of `.fogon/contracts/orchestrator.yaml`. It translates and delegates; the rules are
//! in `fogon-core`.
//!
//! - Every route checks the protocol (`Fogon-Protocol: 1`, `426` otherwise), the token and its
//!   scope before it reads a body; bodies are capped (1 MiB, 16 KiB for a person's text).
//! - Errors carry a stable code and never an internal detail or a token.
//! - `POST /v1/runtime/claim` is the long-poll (up to 30 s) over a [`TokioWaker`]; `GET /v1/events`
//!   is a resumable SSE over an [`EventHub`], which is also the control plane's event bus.

mod audit;
mod caller;
mod crypto;
mod error;
mod hub;
mod server;
mod waker;
mod webhook;

pub use crypto::Sha256Tokens;
pub use hub::EventHub;
pub use server::{CONTRACT_VERSION, LONG_POLL_MAX_MS, OrchestratorApi};
pub use waker::TokioWaker;
