//! Fogón's side of Brasa (D66): which task an agent run works on, whether untrusted text reached
//! it, and whether the run's agent owes its reflection. Brasa defines the ports ([`Host`]); this crate
//! implements them over the orchestrator's issue threads, read with the run's own credential.
//!
//! Every call reads the run again: under a warm agent process the run changes between turns.
//! Anything that cannot be read fails closed: no task, and the run counts as tainted.
//!
//! [`Host`]: brasa_mcp::Host

mod host;
mod pack;
mod reflection;
mod run;

pub use host::is_tainted;
pub use host::{FogonHost, PROJECT_PROFILE, project_identity};
pub use pack::turn_pack;
pub use reflection::{REFLECT_AT, Reflection, reflection_instruction, reflection_state};
pub use run::{Connect, ENV_FILE, EnvRun, RunAccess, RunPorts, RunSource, Runs, access, read_turn};
