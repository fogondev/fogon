//! Fogón core: the domain and the use cases of every bounded context.
//!
//! This crate has no I/O. Each context declares the ports it needs as traits
//! in its `application` module, and the adapter crates (`fogon-multica`,
//! `fogon-sqlite`, ...) implement them. The binaries wire both together.
//!
//! Contexts:
//! - [`evals`]: brigade evals, cases graded by the effects of a role's turn (D48).
//! - [`factory`]: configuration as code (agents, roles, runtimes, projects), `sync` and `doctor`.
//! - [`metrics`]: token usage of the brigade's runs, collected from the orchestrator (D48, D50).
//! - [`qa`]: the QA runner's scenarios and the confinement of their inputs (D53).
//! - [`workflow`]: gates, tasks and the structured messages between agents (D16).
//! - [`memory`]: role, project and episodic memory, with proposals and approval.
//! - [`shared`]: value objects used by more than one context.

pub mod evals;
pub mod factory;
pub mod memory;
pub mod metrics;
pub mod qa;
pub mod shared;
pub mod workflow;
