//! The definitions of the work tools the agent sees (D122). The orchestrator answers them; this
//! side only says what they are called, what they take and when to use them.

use std::sync::Arc;

use brasa_mcp::BrasaServer;
use fogon_core::problem::domain::{Kind, MAX_DETAILS, MAX_SUMMARY};
use rmcp::model::{JsonObject, Tool};
use serde_json::json;

/// The name of the tool.
pub(crate) const PROBLEM: &str = "report_problem";

/// What the agent reads. It names what to report, what never to include and what to expect: the
/// reason is given so the agent can decide for itself (D98).
const DESCRIPTION: &str = "Report that your task or its environment is broken in a way you cannot fix yourself: a credential that no longer works, a file the task needs that is missing, a tool that fails or fails in silence, or a task that cannot be done as written. Name what is broken, in one line, and where (the tool, the path, the service). Never include secret values (tokens, passwords, keys) or the contents of files: a person reads the report later and it is kept. Report each problem once, then carry on with whatever it does not block. Nobody answers during an unattended run; you always get the same acknowledgment.";

/// What an agent adds to the server's instructions.
const PROBLEM_INSTRUCTIONS: &str = "If something you cannot fix is broken (a credential, a missing file, a tool that fails in silence), call `report_problem` once and carry on with what you can do. Never put secrets or file contents in a report.";

/// The tool, for `tools/list`.
pub(crate) fn problem_tool() -> Tool {
    let kinds: Vec<&str> = Kind::ALL.map(Kind::id).into();
    let schema = json!({
        "type": "object",
        "properties": {
            "kind": {
                "type": "string",
                "enum": kinds,
                "description": "What is broken: credential (a token or login that does not work), missing_file (a file or directory the task needs is not there), tool_failure (a tool that fails or returns nothing or something wrong), environment (the machine, network or toolchain is not what the task needs), task_unclear (the task cannot be done as written), other."
            },
            "summary": {
                "type": "string",
                "minLength": 1,
                "maxLength": MAX_SUMMARY,
                "description": "One line: what is broken and where. No secret values."
            },
            "details": {
                "type": "string",
                "maxLength": MAX_DETAILS,
                "description": "Optional: what you tried and what you saw. No secret values and no file contents."
            }
        },
        "required": ["kind", "summary"],
        "additionalProperties": false
    });
    let serde_json::Value::Object(schema) = schema else {
        unreachable!("an object literal")
    };
    Tool::new(PROBLEM, DESCRIPTION, std::sync::Arc::new(schema))
}

fn object(schema: serde_json::Value) -> Arc<JsonObject> {
    let serde_json::Value::Object(schema) = schema else {
        unreachable!("an object literal")
    };
    Arc::new(schema)
}

/// What the agent adds to what Brasa's server says at start.
pub(crate) const INSTRUCTIONS: &str = "You work on one ticket. `get_ticket` tells you its title, description and thread. When you finish a turn, call `deliver_result` once: outcome `done` for an answer, `review` for a change a person must look at (with its pull requests), `blocked` for a question you need answered. Call `link_pr` for each pull request you open. When work belongs to another agent or project, `create_ticket` hands it over (only where you are allowed to). If something you cannot fix is broken (a credential, a missing file, a tool that fails in silence), call `report_problem` once and carry on with what you can do. Never put secrets or file contents in any of them.";

fn get_ticket() -> Tool {
    Tool::new(
        "get_ticket",
        "The ticket of this run: its key, title, description, status, the pull requests linked so far and the recent messages of its thread. Call it at the start of a turn.",
        object(json!({"type": "object", "properties": {}, "additionalProperties": false})),
    )
}

fn deliver_result() -> Tool {
    Tool::new(
        "deliver_result",
        "Say how this turn ends. `done`: the ticket is answered or finished. `review`: you changed something and a person must look at it. `blocked`: you cannot go on without an answer from a person. Call it once, when you are done. The optional `reflection` is one short lesson for the project's memory, in plain text.",
        object(json!({
            "type": "object",
            "properties": {
                "outcome": {"type": "string", "enum": ["done", "review", "blocked"]},
                "summary": {"type": "string", "minLength": 1, "maxLength": 16000, "description": "What you did, or what you need, in plain words."},
                "pull_requests": {"type": "array", "maxItems": 20, "items": {"type": "string"}, "description": "URLs of the pull requests you opened."},
                "reflection": {"type": "string", "maxLength": 600, "description": "One lesson for future work on this project. Plain text."}
            },
            "required": ["outcome", "summary"],
            "additionalProperties": false
        })),
    )
}

fn link_pr() -> Tool {
    Tool::new(
        "link_pr",
        "Link a pull request you opened to the ticket.",
        object(json!({
            "type": "object",
            "properties": {"url": {"type": "string", "description": "The pull request's URL (http or https)."}},
            "required": ["url"],
            "additionalProperties": false
        })),
    )
}

fn criteria_schema() -> serde_json::Value {
    json!({
        "type": "array", "minItems": 1, "maxItems": 20,
        "items": {"type": "string", "minLength": 1, "maxLength": 500},
        "description": "How a person will know it is done: one checkable line each."
    })
}

/// `propose_ticket` (S9, T5.4): the only way a conversation turns into work. It stores a proposal;
/// nothing is created until a person confirms it in the app.
fn propose_ticket() -> Tool {
    Tool::new(
        "propose_ticket",
        "Propose a ticket for the work the person and you agreed on. It does NOT create anything: the person sees the proposal in the app and confirms or rejects it, and only a confirmation makes the ticket and starts the work, from the ticket alone (not from this conversation), so put everything the work needs in the description. Propose when the person wants the change made; do not propose while the conversation is still open-ended. The agent of a whole workspace may add `children`: one ticket per project.",
        object(json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "minLength": 1, "maxLength": 120, "description": "One line."},
                "description": {"type": "string", "maxLength": 8000, "description": "What to do and why, with what the work needs to know. Plain text."},
                "acceptance_criteria": criteria_schema(),
                "children": {
                    "type": "array", "maxItems": 10,
                    "description": "Only for the agent of a whole workspace: a ticket for each project involved.",
                    "items": {
                        "type": "object",
                        "properties": {
                            "project": {"type": "string", "minLength": 1, "maxLength": 100},
                            "title": {"type": "string", "minLength": 1, "maxLength": 120},
                            "description": {"type": "string", "maxLength": 8000},
                            "acceptance_criteria": criteria_schema()
                        },
                        "required": ["project", "title", "acceptance_criteria"],
                        "additionalProperties": false
                    }
                }
            },
            "required": ["title", "acceptance_criteria"],
            "additionalProperties": false
        })),
    )
}

/// `create_ticket` (S13, T7.2, D160): how an agent hands work to another. The orchestrator checks
/// what this agent may create and where; the server only says what the tool takes.
fn create_ticket() -> Tool {
    Tool::new(
        "create_ticket",
        "Hand work to another agent: create a ticket with a structured body. Only for work that is outside your own ticket and that someone else must do; do not use it for what you can do yourself. `project` names the project the work is for (it goes straight to the queue, for that project's agent or the `agent` you name); leave it out for a ticket of the whole workspace (planning, it starts no work). The orchestrator refuses it when you are not allowed to create there, when this ticket is already two tickets deep in a chain of tickets made by agents, after ten tickets in one run, and in a run that reads text from outside. Put everything the work needs in the description: the other agent sees the ticket only.",
        object(json!({
            "type": "object",
            "properties": {
                "title": {"type": "string", "minLength": 1, "maxLength": 120, "description": "One line."},
                "description": {"type": "string", "maxLength": 8000, "description": "What to do and why, with what the work needs to know. Plain text."},
                "acceptance_criteria": criteria_schema(),
                "project": {"type": "string", "minLength": 1, "maxLength": 100, "description": "The project the work is for, in your workspace; absent: a ticket of the workspace."},
                "agent": {"type": "string", "minLength": 1, "maxLength": 32, "description": "Optional: an agent assigned to that project; absent: the project's default agent."}
            },
            "required": ["title", "acceptance_criteria"],
            "additionalProperties": false
        })),
    )
}

/// Every tool the agent has: the work tools and Brasa's memory tools.
pub(crate) fn all() -> Vec<Tool> {
    let mut tools = vec![
        get_ticket(),
        deliver_result(),
        link_pr(),
        create_ticket(),
        problem_tool(),
    ];
    tools.extend(BrasaServer::tool_definitions());
    tools
}

/// Everything a conversation turn may list, before the filter: [`all`] and `propose_ticket`.
fn with_talk_tools() -> Vec<Tool> {
    let mut tools = all();
    tools.push(propose_ticket());
    tools
}

/// The instructions the server gives its client.
pub(crate) fn instructions() -> String {
    format!("{INSTRUCTIONS}\n\n{PROBLEM_INSTRUCTIONS}")
}

/// The tools of a conversation turn (S9, T5.2, T5.4): the memory reads, and `propose_ticket`,
/// which creates nothing until a person confirms it. Nothing else writes or delivers. The host that answers the calls refuses the rest too (`WorkTools`).
pub(crate) const TALK_TOOLS: [&str; 3] = ["recall", "context_pack", "propose_ticket"];

/// The tools of a conversation: the memory reads and `propose_ticket`, which only stores a
/// proposal for a person to confirm. `propose_ticket` is not a tool of a work run.
pub(crate) fn talk() -> Vec<Tool> {
    with_talk_tools()
        .into_iter()
        .filter(|tool| TALK_TOOLS.contains(&tool.name.as_ref()))
        .collect()
}

/// What a conversation adds to what Brasa's server says at start.
pub(crate) fn talk_instructions() -> String {
    "You are in a conversation: there is no ticket, and nothing here changes anything. `recall` and `context_pack` read the project's memory; use them when earlier work could answer the question. When the person wants a change made, call `propose_ticket` once the request is clear: it only offers the ticket, and a person confirms it in the app before any work starts."
        .to_owned()
}
