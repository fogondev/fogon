//! The orchestrator's work (D116 to D131): tickets with keys, their messages, the runs of the agent
//! on them, the ordered events of a run, and the queue with its leases.
//!
//! [`domain`] is pure: state machines, the claim policy, lease expiry and event ordering as
//! functions. [`application`] holds the control-plane use cases as steps (`claim_once`,
//! `sweep_leases`) over the output ports; loops and timers belong to the entry points, never here.
//! `testing` has the in-memory doubles and the store conformance suite, behind the `testing`
//! feature so no production build carries them.

pub mod application;
pub mod domain;
pub mod runtime;

#[cfg(any(test, feature = "testing"))]
pub mod testing;
