//! Brasa's MCP tools for agents.
//!
//! [`BrasaServer`] is an `rmcp` server handler with six tools: `remember`, `recall`,
//! `context_pack`, `outcomes`, `reflect` and `consolidate`. The host embeds it in its own
//! MCP server process and decides three things the agent never does:
//!
//! - **who the agent is** ([`Identity`]: memory space, profile and agent), fixed at start;
//! - **which task a call is about** ([`Host::task`]: the host checks the agent's claim);
//! - **whether the run is tainted** ([`Host::tainted`]: it read untrusted text).
//!
//! Tool input never carries identity or taint, so an agent cannot write as another profile
//! or clear its own taint.
//!
//! ```no_run
//! # async fn demo(memory: std::sync::Arc<dyn brasa_mcp::AgentMemory>) {
//! use brasa_mcp::{BrasaServer, Identity, Settings, StaticHost};
//! use rmcp::ServiceExt;
//!
//! let identity = Identity::new("acme", "reviewer", "reviewer-1").unwrap();
//! let host = std::sync::Arc::new(StaticHost::new(identity, false));
//! let server = BrasaServer::new(memory, host, Settings::default());
//! let running = server.serve(rmcp::transport::stdio()).await.unwrap();
//! running.waiting().await.unwrap();
//! # }
//! ```

mod host;
mod memory;
mod server;

pub use host::{Host, HostError, Identity, StaticHost};
pub use memory::AgentMemory;
pub use server::{BrasaServer, Settings};
