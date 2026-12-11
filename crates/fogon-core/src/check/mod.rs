//! The final deterministic check of a pull request (D76, D77): the required checks of its head,
//! the criteria mapped to tests, and the table that shows both. Pure rules over what the
//! [`application::Forge`] port returns; `fogon check` (E5) builds on it.

pub mod application;
pub mod domain;
