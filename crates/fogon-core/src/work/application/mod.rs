//! The control-plane use cases (D117, D123): what the orchestrator does with tickets, messages and
//! runs, as steps over output ports. A runtime or an entry point drives them: this module has no
//! loop, no timer and no thread. `claim_once` takes one run, `sweep_leases` is one pass; whoever
//! hosts the orchestrator calls them on its own schedule (a long-poll, every 10 s).

mod audit;
mod auth;
mod control_plane;
mod error;
mod ports;
mod prompts;
mod secrets;
mod triggers;
pub mod wire;

pub use audit::{Actor, ActorKind, AuditEntry, AuditLog, AuditOutcome, AuditQuery, NoAuditLog};
pub use auth::{
    Access, AuthError, AuthService, AuthStore, IssuedToken, LONG_POLL_MAX_MS, ONLINE_WINDOW_MS,
    Principal, RegisterRuntime, Registered, RuntimeRecord, RuntimeView, TokenCrypto, TokenKind,
    TokenRecord, authorize, authorize_in, check_public_key,
};
pub use control_plane::{
    AgentOverrides, AgentTicket, Completion, ControlPlane, CreateAgentTicket, CreateTicket,
    CreateWorkspaceTicket, EventsAck, HeartbeatReply, OpenConversation, Ports, PostMessage, Posted,
    ProjectStats, ProposalView, ProposeChild, ProposeTicket, RunTask, SweepReport, TicketOutcome,
    WorkspaceTicketView,
};
pub use error::WorkError;
pub use ports::{
    AgentTemplates, Changes, Claimed, Clock, Committed, ConversationFilter, DomainEvent,
    EmptyPromptSource, EventBus, IdSource, NewTicket, NewWorkspaceTicket, NoAgentTemplates,
    NoPullStats, NoTools, NoopEventBus, NoopQueueWaker, ParentLink, PromptPack, PromptSource,
    ProposalDecision, PullStats, PullStatsError, QueueWaker, StaticPullStats, TicketFilter,
    ToolHost, TriggerDelivery, WorkStore,
};
pub use prompts::{
    HarnessCatalog, HarnessPromptSource, MemoryPacks, RenderedHarness, StaticHarnessCatalog,
    task_name,
};
pub use secrets::{SecretService, SecretStore};
pub use triggers::{
    Applied, Fired, PollReport, RepoEventSource, RepoEvents, TriggerPoller, TriggerService,
    TriggerStore,
};

#[cfg(test)]
#[path = "tests/agent_templates.rs"]
mod agent_templates_tests;
#[cfg(test)]
#[path = "tests/agents.rs"]
mod agents_tests;
#[cfg(test)]
#[path = "tests/conversations.rs"]
mod conversations_tests;
#[cfg(test)]
#[path = "tests/guardrails.rs"]
mod guardrails_tests;
#[cfg(test)]
#[path = "tests/mcp_servers.rs"]
mod mcp_servers_tests;
#[cfg(test)]
mod prompts_tests;
#[cfg(test)]
#[path = "tests/proposals.rs"]
mod proposals_tests;
#[cfg(test)]
#[path = "tests/pull_request_rules.rs"]
mod pull_request_rules_tests;
#[cfg(test)]
#[path = "tests/sandbox_image.rs"]
mod sandbox_image_tests;
#[cfg(test)]
#[path = "tests/secrets.rs"]
mod secrets_tests;
#[cfg(test)]
#[path = "tests/talk_settings.rs"]
mod talk_settings_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
#[path = "tests/ticket_agents.rs"]
mod ticket_agents_tests;
#[cfg(test)]
#[path = "tests/triggers.rs"]
mod triggers_tests;
#[cfg(test)]
#[path = "tests/turns.rs"]
mod turns_tests;
#[cfg(test)]
mod wire_tests;
#[cfg(test)]
#[path = "tests/workspace_tickets.rs"]
mod workspace_tickets_tests;
#[cfg(test)]
#[path = "tests/workspaces.rs"]
mod workspaces_tests;
