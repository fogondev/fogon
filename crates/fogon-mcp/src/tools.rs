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
pub(crate) const INSTRUCTIONS: &str = "You work on one ticket. `get_ticket` tells you its title, description and thread. When you finish a turn, call `deliver_result` once: outcome `done` for an answer, `review` for a change a person must look at (with its pull requests), `blocked` for a question you need answered. Call `link_pr` for each pull request you open. If something you cannot fix is broken (a credential, a missing file, a tool that fails in silence), call `report_problem` once and carry on with what you can do. Never put secrets or file contents in any of them.";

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

/// Every tool the agent has: the work tools and Brasa's memory tools.
pub(crate) fn all() -> Vec<Tool> {
    let mut tools = vec![get_ticket(), deliver_result(), link_pr(), problem_tool()];
    tools.extend(BrasaServer::tool_definitions());
    tools
}

/// The instructions the server gives its client.
pub(crate) fn instructions() -> String {
    format!("{INSTRUCTIONS}\n\n{PROBLEM_INSTRUCTIONS}")
}

/// The tools of a conversation turn (S9, T5.2): the memory reads and nothing that writes or
/// delivers. The host that answers the calls refuses the rest too (`WorkTools`).
pub(crate) const TALK_TOOLS: [&str; 2] = ["recall", "context_pack"];

/// The tools of a conversation: [`all`] without the ones that write, deliver or need a ticket.
pub(crate) fn talk() -> Vec<Tool> {
    all()
        .into_iter()
        .filter(|tool| TALK_TOOLS.contains(&tool.name.as_ref()))
        .collect()
}

/// What a conversation adds to what Brasa's server says at start.
pub(crate) fn talk_instructions() -> String {
    "You are in a conversation: there is no ticket, and nothing here changes anything. `recall` and `context_pack` read the project's memory; use them when earlier work could answer the question."
        .to_owned()
}
