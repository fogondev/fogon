//! The agent's tools on the orchestrator's side (D122, D128): the work tools (`get_ticket`,
//! `deliver_result`, `report_problem`, `link_pr`) as a [`ToolHost`] over the control plane, and
//! Brasa's memory tools and context pack for the project of the run.
//!
//! Brasa runs here, next to the state database, with one writer. The agent reaches it through
//! `fogon-mcp`, the runtime's gateway and the orchestrator's tool endpoint; the space is always
//! the project of the run, never an argument of the call (D107).
//!
//! [`ToolHost`]: fogon_core::work::application::ToolHost

mod memory;
mod work_tools;

pub use memory::{
    BrasaTools, MemoryReview, PROJECT_PROFILE, PendingProposal, ProjectWorkspaces, ReviewError,
    agent_space, open_review, project_identity, project_space,
};
pub use work_tools::{MemoryTools, TALK_TOOLS, WorkTools};
