//! # Brasa
//!
//! Memory and context for teams of AI agents.
//!
//! Brasa keeps what a team of agents learns in three tiers and hands each agent, at the start of
//! each run, a context pack that fits a token budget:
//!
//! - **Working** memory: notes an agent writes while it works on a task. They die with the task.
//! - **Episodic** memory: lessons from finished tasks, each backed by a verifiable
//!   [`Outcome`](domain::Outcome) of that task (a review verdict, a CI result, a merge). They
//!   expire when nobody confirms them.
//! - **Semantic** memory: the rules of a [`Profile`](domain::ProfileId), promoted from episodic
//!   memory by deterministic rules, never by the agent's own say-so.
//!
//! Dead entries move to an archive that agents never read. Every change is recorded as an
//! [`Event`](domain::Event).
//!
//! This crate holds the domain, the rules and the use cases. It does no I/O: storage, the clock
//! and the evidence of outcomes come in through the [ports](application::ports). The
//! `brasa-sqlite` crate implements storage.
//!
//! ```
//! use brasa_core::domain::{Policy, Tier};
//!
//! let policy = Policy::default();
//! assert_eq!(policy.episodic_days, 45);
//! assert_eq!(Tier::Semantic.as_str(), "semantic");
//! ```

pub mod application;
pub mod domain;

pub use application::Brasa;
