//! Pure rules of the work (D119, D126): no I/O, no clock and no id source of its own. Every
//! function takes the time it needs as an argument, so each rule is a unit test.
//!
//! The ticket machine and the run machine are the tables of the design; a move that is not in a
//! table is a [`DomainError`]. The claim policy, lease expiry and event ordering are functions over
//! plain values that the stores and the use cases both call, so one rule has one implementation.

mod agent;
mod claim;
mod conversation;
mod egress;
mod error;
mod event;
mod guardrails;
mod ids;
mod key;
mod lease;
mod mcp;
mod message;
mod project;
mod proposal;
mod run;
mod secret;
mod ticket;
mod trigger;
mod workspace;

pub use agent::{
    Agent, AgentName, AgentTemplate, CanCreate, DEFAULT_TALK_BUDGET_TOKENS, DEFAULT_TEMPLATE,
    HARNESSES, MAX_SANDBOX_IMAGE, TalkConfig, TalkSettings, validate_harness,
    validate_sandbox_image,
};
pub use claim::{ClaimContext, ClaimRequest, ClaimStamp, agent_of, apply_claim, plan};
pub use conversation::{
    Conversation, ConversationMessage, ConversationStatus, DEFAULT_CONVERSATION_TITLE,
    MAX_CONVERSATION_TITLE_CHARS, NewConversationMessage, validate_provider_session,
};
pub use egress::{EgressInputs, egress_allowlist, git_host, registry_hosts};
pub use error::DomainError;
pub use event::{Accepted, EventKind, MAX_BATCH_EVENTS, MAX_EVENT_BYTES, RunEvent, accept_events};
pub use guardrails::{
    CommandPattern, CommandRules, GuardLimits, GuardScript, Guardrails, HostPattern, MAX_ENTRIES,
    NetworkRules, PathPattern, PrRules, PullChange,
};
pub use ids::{ConversationId, MessageId, ProposalId, RunId, TicketId};
pub use key::{KeyPrefix, TicketKey};
pub use lease::{Expiry, HEARTBEAT_MS, LEASE_TTL_MS, MAX_ATTEMPTS, expiry};
pub use mcp::{
    FOGON_SERVER, MAX_MCP_ARGS, MAX_MCP_INSTALL, MAX_MCP_NAME, MAX_MCP_SECRETS, MAX_MCP_SERVERS,
    MAX_MCP_TEXT, MAX_MCP_TOOL_NAME, MAX_MCP_TOOLS, McpServer, McpTransport, mcp_allowlist,
    validate_mcp_servers,
};
pub use message::{Author, MAX_MESSAGE_BYTES, Message, NewMessage};
pub use project::{
    AgentProfile, DEFAULT_MAX_CONCURRENT_RUNS, DEFAULT_MAX_RUN_MINUTES, Project, Repo,
};
pub use proposal::{
    MAX_CHILDREN, MAX_CRITERIA, MAX_CRITERION_CHARS, MAX_PENDING_PROPOSALS,
    MAX_PROPOSED_DESCRIPTION_BYTES, MAX_PROPOSED_TITLE_CHARS, ProposalStatus, ProposedChild,
    ProposedTicket, TicketProposal,
};
pub use run::{
    CancelEffect, ClaimGrant, Failure, Lease, Outcome, Requirements, Run, RunStatus, RunUsage,
    WATCHDOG_GRACE_MS,
};
pub use secret::{
    AGE_ARMOR_HEADER, MAX_CIPHERTEXT_BYTES, MAX_SECRET_NAME_CHARS, MAX_SECRET_RECIPIENTS,
    RunSecret, SecretName, SecretScope, SecretSummary, check_ciphertexts,
};
pub use ticket::{
    Creation, MAX_CHAIN_DEPTH, MAX_CREATED_PER_RUN, MAX_TITLE_CHARS, Origin, Ticket, TicketDraft,
    TicketResult, TicketSession, TicketStatus, WorkspaceTicket, derive_parent_status, title_from,
};
pub use trigger::{
    DEFAULT_BODY_TEMPLATE, DEFAULT_TITLE_TEMPLATE, MAX_DELIVERY_BYTES, MAX_TEMPLATE_CHARS,
    MAX_TRIGGER_LIST, Trigger, TriggerEvent, TriggerName, TriggerSource, is_delivery_id,
};
pub use workspace::{DEFAULT_WORKSPACE, Workspace, WorkspaceName};

#[cfg(test)]
mod conversation_tests;
#[cfg(test)]
mod egress_tests;
#[cfg(test)]
mod guardrails_tests;
#[cfg(test)]
mod proposal_tests;
#[cfg(test)]
mod tests;
