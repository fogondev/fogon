//! SQLite adapter of the state store (D8, D42): implements `fogon_core::factory::application::StateStore`
//! with `sea-query` and `sqlx`, applying versioned, dialect-neutral migrations when it opens.

mod activity;
mod approvals;
mod chat;
mod db;
mod inspect;
mod location;
mod metrics;
mod migrations;
mod problems;
mod schema;
mod store;
mod work;
mod work_auth;

#[cfg(test)]
mod hardening_tests;
#[cfg(test)]
mod migrations_tests;

pub use location::{StateLocationError, resolve_state_path};
pub use store::SqliteStateStore;
pub use work::SqliteWorkStore;
