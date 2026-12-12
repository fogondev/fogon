//! The MCP tools an agent may call (S7, T3.5, D144). `fogon`'s own tools are always open (what
//! each of them may do is the gateway's rule, and the `talk` profile closes the write ones). A
//! tool of any other server passes only when the policy lists that server and that tool: an
//! unknown server, a tool that is not listed and a name that is not `mcp__<server>__<tool>` are
//! blocked, so the guard fails closed.

use super::policy::Policy;
use super::{Blocked, Check};

/// The server whose tools are always open.
const FOGON: &str = "fogon";

/// Decides one `mcp__*` call.
pub(super) fn check_tool(tool: &str, policy: &Policy) -> Check {
    let named = tool
        .strip_prefix("mcp__")
        .and_then(|rest| rest.split_once("__"))
        .filter(|(server, name)| !server.is_empty() && !name.is_empty());
    let Some((server, name)) = named else {
        return Err(Blocked::new(format!(
            "{} is not an MCP tool of the form mcp__<server>__<tool>",
            printable(tool)
        )));
    };
    if server == FOGON {
        return Ok(());
    }
    match policy.mcp.get(server) {
        None => Err(Blocked::new(format!(
            "{} is not a declared MCP server of this agent",
            printable(server)
        ))),
        Some(tools) if tools.iter().any(|allowed| allowed == name) => Ok(()),
        Some(_) => Err(Blocked::new(format!(
            "{} is not in the allowed tools of the MCP server {}",
            printable(tool),
            printable(server)
        ))),
    }
}

/// The text without control characters and cut, so the one-line message stays one line.
fn printable(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { '?' } else { c })
        .take(80)
        .collect()
}
