//! Fogón's side of Brasa (D66): which task an agent run works on, whether untrusted text reached
//! it, and the gate verdicts that count as outcomes. Brasa defines the ports ([`Host`],
//! [`EvidenceProvider`]); this crate implements them over the orchestrator's issue threads, read
//! with the run's own credential.
//!
//! Every call reads the run again: under a warm agent process the run changes between turns.
//! Anything that cannot be read fails closed: no task, and the run counts as tainted.
//!
//! [`Host`]: brasa_mcp::Host
//! [`EvidenceProvider`]: brasa_core::application::ports::EvidenceProvider

mod evidence;
mod host;
mod pack;
mod reflection;
mod run;

pub use evidence::GateEvidence;
pub use host::is_tainted;
pub use host::{FogonHost, PROJECT_PROFILE, project_identity};
pub use pack::turn_pack;
pub use reflection::{
    REFLECT_AT, Reflection, Scheduled, reflection_instruction, reflection_state,
    schedule_reflection,
};
pub use run::{Connect, ENV_FILE, EnvRun, RunAccess, RunPorts, RunSource, Runs, access, read_turn};
