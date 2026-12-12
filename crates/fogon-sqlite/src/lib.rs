//! SQLite adapter of the state store (D8, D42): implements `fogon_core::factory::application::StateStore`
//! with `sea-query` and `sqlx`, applying versioned, dialect-neutral migrations when it opens.

mod approvals;
mod audit;
mod chat;
mod conversations;
mod db;
mod inspect;
mod location;
mod migrations;
mod problems;
mod proposals;
mod schema;
mod secrets;
mod store;
mod triggers;
mod turns;
mod work;
mod work_auth;
mod workspace_tickets;

#[cfg(test)]
mod hardening_tests;
#[cfg(test)]
mod migrations_tests;

pub use location::{StateLocationError, resolve_state_path};
pub use store::SqliteStateStore;
pub use work::SqliteWorkStore;
