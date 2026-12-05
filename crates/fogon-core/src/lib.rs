//! Fogón core: the domain and the use cases of every bounded context.
//!
//! This crate has no I/O. Each context declares the ports it needs as traits
//! in its `application` module, and the adapter crates (`fogon-multica`,
//! `fogon-sqlite`, ...) implement them. The binaries wire both together.
//!
//! Contexts:
//! - [`factory`]: configuration as code (agents, roles, runtimes, projects), `sync` and `doctor`.
//! - [`workflow`]: gates, tasks and the structured messages between agents (D16).
//! - [`memory`]: role, project and episodic memory, with proposals and approval.
//! - [`shared`]: value objects used by more than one context.

pub mod factory;
pub mod memory;
pub mod shared;
pub mod workflow;
