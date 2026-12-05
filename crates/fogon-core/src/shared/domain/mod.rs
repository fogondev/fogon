//! Shared value objects.

mod name;
mod quote;
mod secret;

pub use name::{InvalidName, Name};
pub use quote::quote;
pub use secret::Secret;
