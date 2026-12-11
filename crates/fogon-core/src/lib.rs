//! Fogón core: the domain and the use cases of every bounded context.
//!
//! This crate has no I/O. Each context declares the ports it needs as traits
//! in its `application` module, and the adapter crates (`fogon-multica`,
//! `fogon-sqlite`, ...) implement them. The binaries wire both together.
//!
//! Contexts:
//! - [`approval`]: the cards after a guard refusal, and what "Always allow" may add (D59).
//! - [`chat`]: the chat with the project's agent (D57): cards, authors, answers and the thread.
//! - [`evals`]: evals, cases graded by the effects of an agent's turn (D48).
//! - [`factory`]: configuration as code (agents, roles, runtimes, projects), `sync` and `doctor`.
//! - [`mod@line`]: the action lines of the stations, summarized from run messages, never raw (FOGO-92).
//! - [`metrics`]: token usage of the agents' runs, collected from the orchestrator (D48, D50).
//! - [`pass`]: an issue's pull requests as GitHub sees them and what each gate checked (FOGO-94).
//! - [`qa`]: the QA runner's scenarios and the confinement of their inputs (D53).
//! - [`workflow`]: gates, tasks and the structured messages between agents (D16).
//! - [`shared`]: value objects used by more than one context.

pub mod approval;
pub mod chat;
pub mod check;
pub mod evals;
pub mod factory;
pub mod issue_thread;
pub mod line;
pub mod metrics;
pub mod pass;
pub mod qa;
pub mod shared;
