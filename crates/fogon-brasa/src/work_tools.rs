//! The work tools of the agent (D122): `get_ticket`, `deliver_result`, `report_problem`,
//! `link_pr` and, through a port, the memory tools (D128). [`WorkTools`] is the [`ToolHost`] of
//! the control plane: the HTTP adapter (or the local link) checks that the calling runtime holds
//! the run and only then asks it.

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use serde_json::{Value, json};

use fogon_core::problem::domain::{ACK, NewProblem};
use fogon_core::work::application::{
    ControlPlane, CreateAgentTicket, ProposeChild, ProposeTicket, TicketOutcome, ToolHost,
};
use fogon_core::work::domain::{AgentName, Run, Ticket};
use fogon_core::work::runtime::{ToolCall, ToolReply};

/// The most messages of the thread `get_ticket` returns.
const THREAD_MESSAGES: u32 = 20;

/// The only tools a conversation turn may call (S9, T5.2, T5.4): the memory reads and
/// `propose_ticket`, which stores a proposal and creates no ticket (a person confirms it in the
/// app). Everything else either writes (`remember`, `reflect`, `consolidate`), delivers
/// (`deliver_result`, `link_pr`), reports (`report_problem`) or needs a ticket (`get_ticket`), and
/// a conversation has none of those. `fogon-mcp` lists these for a turn; this is the wall that
/// holds if a server lists more.
pub const TALK_TOOLS: [&str; 3] = ["recall", "context_pack", "propose_ticket"];

/// The memory tools (Brasa, on the orchestrator's side). The space is the run's project, fixed by
/// the host: a call never chooses it (D107).
#[async_trait]
pub trait MemoryTools: Send + Sync {
    /// Answers `call` for `ticket`, or none when `call.tool` is not a memory tool.
    async fn call(&self, ticket: &Ticket, call: &ToolCall) -> Option<ToolReply>;

    /// What the agent learned in a finished turn, as a proposal for the project's memory.
    ///
    /// # Errors
    /// A reason for the agent when the proposal could not be kept.
    async fn propose(&self, ticket: &Ticket, reflection: &str) -> Result<(), String>;
}

/// The tools of the work, over the control plane.
#[derive(Clone)]
pub struct WorkTools {
    plane: ControlPlane,
    memory: Option<Arc<dyn MemoryTools>>,
    /// Projects whose agent reads text from outside the workspace (D67): their runs are tainted
    /// and create no tickets (D160).
    reading_outside: BTreeSet<String>,
}

fn ok(value: &Value) -> ToolReply {
    ToolReply {
        content: value.to_string(),
        is_error: false,
    }
}

fn error(message: &str) -> ToolReply {
    ToolReply {
        content: json!({ "error": message }).to_string(),
        is_error: true,
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Deliver {
    outcome: String,
    summary: String,
    #[serde(default)]
    pull_requests: Vec<String>,
    reflection: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Link {
    url: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Proposed {
    title: String,
    #[serde(default)]
    description: String,
    acceptance_criteria: Vec<String>,
    #[serde(default)]
    children: Vec<ProposedChildArgs>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProposedChildArgs {
    project: String,
    title: String,
    #[serde(default)]
    description: String,
    acceptance_criteria: Vec<String>,
}

/// The arguments of `create_ticket`: the work and where it goes, nothing about who, what origin
/// or how deep (those are the platform's, D160).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateTicketArgs {
    title: String,
    #[serde(default)]
    description: String,
    acceptance_criteria: Vec<String>,
    project: Option<String>,
    agent: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Problem {
    kind: String,
    summary: String,
    details: Option<String>,
}

impl WorkTools {
    /// The tools over `plane`, without memory.
    #[must_use]
    pub fn new(plane: ControlPlane) -> Self {
        Self {
            plane,
            memory: None,
            reading_outside: BTreeSet::new(),
        }
    }

    /// Marks the projects whose agents read text from outside (D67): `create_ticket` refuses their
    /// runs, the same way their memory counts as tainted.
    #[must_use]
    pub fn reading_outside(mut self, projects: impl IntoIterator<Item = String>) -> Self {
        self.reading_outside = projects.into_iter().collect();
        self
    }

    /// Adds the memory tools.
    #[must_use]
    pub fn with_memory(mut self, memory: Arc<dyn MemoryTools>) -> Self {
        self.memory = Some(memory);
        self
    }

    async fn get_ticket(&self, run: &Run) -> ToolReply {
        let ticket = match self.plane.ticket_by_id(&run.ticket).await {
            Ok(ticket) => ticket,
            Err(e) => return error(&e.to_string()),
        };
        let thread = self
            .plane
            .thread(&ticket.key, 0, THREAD_MESSAGES)
            .await
            .unwrap_or_default();
        let messages: Vec<Value> = thread
            .iter()
            .map(|m| json!({ "seq": m.seq, "author": format!("{:?}", m.author).to_lowercase(), "text": m.text }))
            .collect();
        ok(&json!({
            "key": ticket.key.to_string(),
            "project": ticket.project,
            "title": ticket.title,
            "description": ticket.description,
            "status": ticket.status.as_str(),
            "pull_requests": ticket.result.as_ref().map_or_default(|r| r.pull_requests.clone()),
            "messages": messages,
        }))
    }

    async fn deliver(&self, run: &Run, arguments: &str) -> ToolReply {
        let input: Deliver = match serde_json::from_str(arguments) {
            Ok(input) => input,
            Err(e) => return error(&format!("deliver_result: {e}")),
        };
        let outcome = match input.outcome.as_str() {
            "done" => TicketOutcome::Done,
            "review" => TicketOutcome::Review,
            "blocked" => TicketOutcome::Blocked,
            other => {
                return error(&format!(
                    "outcome must be done, review or blocked, not {other:?}"
                ));
            }
        };
        let ticket = match self
            .plane
            .deliver_result(run, outcome, &input.summary, &input.pull_requests)
            .await
        {
            Ok(ticket) => ticket,
            Err(e) => return error(&e.to_string()),
        };
        let mut proposed = false;
        if let (Some(reflection), Some(memory)) = (
            input.reflection.as_deref().filter(|r| !r.trim().is_empty()),
            &self.memory,
        ) {
            match memory.propose(&ticket, reflection).await {
                Ok(()) => proposed = true,
                // The delivery stands; only the reflection is lost, and the agent is told.
                Err(reason) => {
                    return ok(&json!({
                        "status": ticket.status.as_str(),
                        "key": ticket.key.to_string(),
                        "reflection": format!("not kept: {reason}"),
                    }));
                }
            }
        }
        ok(&json!({
            "status": ticket.status.as_str(),
            "key": ticket.key.to_string(),
            "reflection_proposed": proposed,
        }))
    }

    async fn link(&self, run: &Run, arguments: &str) -> ToolReply {
        let input: Link = match serde_json::from_str(arguments) {
            Ok(input) => input,
            Err(e) => return error(&format!("link_pr: {e}")),
        };
        match self.plane.link_pull_request(run, input.url.trim()).await {
            Ok(ticket) => ok(&json!({
                "key": ticket.key.to_string(),
                "pull_requests": ticket.result.map_or_default(|r| r.pull_requests),
            })),
            Err(e) => error(&e.to_string()),
        }
    }

    fn problem(project: &str, run: &Run, arguments: &str) -> ToolReply {
        let input: Problem = match serde_json::from_str(arguments) {
            Ok(input) => input,
            Err(e) => return error(&format!("report_problem: {e}")),
        };
        match NewProblem::clean(
            project,
            &input.kind,
            &input.summary,
            input.details.as_deref(),
            Some(run.id.as_str()),
            0,
        ) {
            // The report itself reaches the stream as a `problem` event the runtime derives from
            // this call: the orchestrator keeps it with the run's events.
            Ok(_) => ToolReply {
                content: ACK.to_owned(),
                is_error: false,
            },
            Err(e) => error(&format!("report_problem: {e}")),
        }
    }
}

impl WorkTools {
    /// `create_ticket` (S13, T7.2, D160): hands work to another agent. A project ticket goes
    /// straight to the queue; a workspace ticket waits in the backlog.
    async fn create_ticket(&self, run: &Run, arguments: &str) -> ToolReply {
        let input: CreateTicketArgs = match serde_json::from_str(arguments) {
            Ok(input) => input,
            Err(e) => return error(&format!("create_ticket: {e}")),
        };
        let agent = match input.agent.as_deref().map(AgentName::new).transpose() {
            Ok(agent) => agent,
            Err(e) => return error(&format!("create_ticket: {e}")),
        };
        let tainted = self.reading_outside.contains(&run.project);
        let request = CreateAgentTicket {
            title: input.title,
            description: input.description,
            acceptance_criteria: input.acceptance_criteria,
            project: input.project,
            agent,
        };
        match self
            .plane
            .create_ticket_as_agent(run, request, tainted)
            .await
        {
            Ok(made) => ok(&json!({
                "key": made.key.to_string(),
                "status": made.status.as_str(),
                "origin": "agent",
                "depth": made.depth,
                "run": made.run.map(|r| r.to_string()),
                "agent": made.agent.map(|a| a.to_string()),
            })),
            Err(e) => error(&format!("create_ticket: {e}")),
        }
    }

    /// `propose_ticket`: stores a proposal for the person to confirm; it creates no ticket.
    async fn propose(&self, run: &Run, arguments: &str) -> ToolReply {
        let input: Proposed = match serde_json::from_str(arguments) {
            Ok(input) => input,
            Err(e) => return error(&format!("propose_ticket: {e}")),
        };
        let proposal = ProposeTicket {
            title: input.title,
            description: input.description,
            acceptance_criteria: input.acceptance_criteria,
            children: input
                .children
                .into_iter()
                .map(|c| ProposeChild {
                    project: c.project,
                    title: c.title,
                    description: c.description,
                    acceptance_criteria: c.acceptance_criteria,
                })
                .collect(),
        };
        match self.plane.propose_ticket_of_turn(run, proposal).await {
            Ok(stored) => ok(&json!({
                "proposal": stored.id.to_string(),
                "status": "pending",
                "note": "Nothing was created: the person confirms or rejects this proposal in the app, and the work starts only after a confirmation.",
            })),
            Err(e) => error(&format!("propose_ticket: {e}")),
        }
    }

    /// A call of a conversation turn: the memory reads, through the ticket-shaped view of the
    /// conversation; anything else is refused whatever the agent's server lists.
    async fn talk(&self, run: &Run, call: &ToolCall) -> ToolReply {
        if !TALK_TOOLS.contains(&call.tool.as_str()) {
            return error(&format!(
                "{} is not available in a conversation: it is read-only",
                call.tool.escape_default()
            ));
        }
        if call.tool == "propose_ticket" {
            return self.propose(run, &call.arguments).await;
        }
        let Some(memory) = &self.memory else {
            return error("the memory is not available");
        };
        let ticket = match self.plane.turn_ticket(run).await {
            Ok(ticket) => ticket,
            Err(e) => return error(&e.to_string()),
        };
        match memory.call(&ticket, call).await {
            Some(reply) => reply,
            None => error(&format!("unknown tool {}", call.tool.escape_default())),
        }
    }
}

#[async_trait]
impl ToolHost for WorkTools {
    async fn call(&self, run: &Run, call: &ToolCall) -> ToolReply {
        if run.is_turn() {
            return self.talk(run, call).await;
        }
        match call.tool.as_str() {
            "get_ticket" => self.get_ticket(run).await,
            "deliver_result" => self.deliver(run, &call.arguments).await,
            "link_pr" => self.link(run, &call.arguments).await,
            "create_ticket" => self.create_ticket(run, &call.arguments).await,
            "report_problem" => {
                let project = match self.plane.ticket_by_id(&run.ticket).await {
                    Ok(ticket) => ticket.project,
                    Err(e) => return error(&e.to_string()),
                };
                Self::problem(&project, run, &call.arguments)
            }
            _ => {
                if let Some(memory) = &self.memory
                    && let Ok(ticket) = self.plane.ticket_by_id(&run.ticket).await
                    && let Some(reply) = memory.call(&ticket, call).await
                {
                    return reply;
                }
                error(&format!("unknown tool {}", call.tool.escape_default()))
            }
        }
    }
}
