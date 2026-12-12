//! Who may call the orchestrator (D129): tokens of five kinds, each in a workspace, what each may reach, and the
//! registry of runtimes. Pure rules and use cases over two ports: [`AuthStore`] keeps the records
//! and [`TokenCrypto`] makes and hashes secrets, so the core has no crypto of its own.
//!
//! A secret is shown once, when it is issued; only its hash is kept. A runtime token reaches the
//! runtime routes and the runs its runtime holds, nothing else; a registration token is single use
//! and expires; a revoked token is refused at once.

mod error;
mod model;
mod ports;
mod service;

pub use error::AuthError;
pub use model::{
    Access, ONLINE_WINDOW_MS, Principal, RegisterRuntime, RuntimeRecord, TokenKind, TokenRecord,
    authorize, authorize_in, check_public_key,
};
pub use ports::{AuthStore, TokenCrypto};
pub use service::{AuthService, IssuedToken, LONG_POLL_MAX_MS, Registered, RuntimeView};

#[cfg(test)]
mod tests;
