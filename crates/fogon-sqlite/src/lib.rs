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
mod routing;
mod schema;
mod store;

#[cfg(test)]
mod hardening_tests;
#[cfg(test)]
mod migrations_tests;
#[cfg(test)]
mod routing_tests;

pub use location::{StateLocationError, resolve_state_path};
pub use store::SqliteStateStore;
