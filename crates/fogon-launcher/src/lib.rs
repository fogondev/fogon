//! The launchers (D120, D125) and the pieces of the Docker Sandboxes runtime (D82) they absorbed.
//!
//! A launcher runs an already built invocation in isolation and yields its output lines, its
//! exit and a way to stop it; it knows nothing of Claude or tickets. `host` runs a plain process
//! (development, tests with `fogon-provider-emulator`); `sbx` runs it inside the project's
//! Docker Sandboxes microVM. `workspace` prepares the ticket's directory with the logic of the old
//! `prepare-run` hook.
//!
//! `config` reads `~/.fogon/sandbox.yaml`; `shim` and `bridge` are the glue of the Multica daemon
//! (the `claude` it starts becomes an `sbx exec`; Brasa stays on the host behind a token per
//! station) and stay until the Multica glue goes (R8).

pub mod bridge;
pub mod config;
pub mod docker;
pub mod env_file;
pub mod gateway;
pub mod host;
mod process;
mod run_files;
pub mod sandbox_facts;
pub mod sbx;
pub mod shim;
pub mod workspace;

pub use docker::DockerLauncher;
pub use gateway::Gateway;
pub use host::HostLauncher;
pub use sbx::{ProjectSbxLauncher, SbxLauncher, gateway_rules};
pub use workspace::GitWorkspace;
