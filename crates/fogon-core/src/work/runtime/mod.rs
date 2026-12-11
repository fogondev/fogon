//! The runtime's side of the work (D117, D127): how a runtime talks to the control plane.
//!
//! [`RuntimeLink`] is the one port a runtime uses to reach the orchestrator. Local mode links it in
//! memory to a [`ControlPlane`](crate::work::application::ControlPlane); a remote runtime links it
//! over HTTP (`fogon-orchestrator-client`). The runtime always calls out: the orchestrator never
//! dials a runtime, so a machine behind NAT can run work for an orchestrator on a server.

mod link;

pub use link::{RuntimeLink, ToolCall, ToolReply};
