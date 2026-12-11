//! Docker Sandboxes runtime (D82): every brigade turn runs inside its project agent's own `sbx` microVM.
//!
//! `config` reads `~/.fogon/sandbox.yaml`; `shim` turns the `claude` the Multica daemon starts
//! into an `sbx exec`; `bridge` keeps Brasa on the host and lets the sandboxes reach it through a
//! token per station.
//!
//! The `sbx` and `docker` calls themselves live in `fogon sandbox` (the command line).

pub mod bridge;
pub mod config;
pub mod shim;
