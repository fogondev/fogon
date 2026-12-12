//! The MCP servers an agent declares (S7, T3.5, D144). `fogon` is always there and is never part
//! of the declaration: it is injected on every run and cannot be declared, edited or removed.
//!
//! A declared server is `stdio` (a command Claude Code starts inside the sandbox) or `http` (a
//! URL). Credentials are secret *names* (S6): the values are decrypted on the runtime for the run
//! and never stored with the declaration. `tools` is an explicit allow-list, closed by default:
//! the guard lets a `mcp__<server>__<tool>` call through only when `<tool>` is listed, so a server
//! with no tools listed is declared but unusable. There is deliberately no `"*"`: naming each tool
//! is what keeps a server that later grows a destructive tool from being reachable unnoticed.

use super::{DomainError, SecretName};
use crate::shared::domain::quote;

/// The server every run has: Fogón's own tools. Reserved.
pub const FOGON_SERVER: &str = "fogon";

/// Most servers an agent declares.
pub const MAX_MCP_SERVERS: usize = 16;
/// Most tools one server lists.
pub const MAX_MCP_TOOLS: usize = 64;
/// Most arguments of a `stdio` command.
pub const MAX_MCP_ARGS: usize = 16;
/// Most secrets one server references.
pub const MAX_MCP_SECRETS: usize = 8;
/// Longest server name, in characters.
pub const MAX_MCP_NAME: usize = 32;
/// Longest tool name, in characters.
pub const MAX_MCP_TOOL_NAME: usize = 64;
/// Longest command, argument or URL, in characters.
pub const MAX_MCP_TEXT: usize = 512;
/// Longest `install` command, in characters.
pub const MAX_MCP_INSTALL: usize = 1024;

/// How the agent reaches a server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum McpTransport {
    /// A command Claude Code starts inside the sandbox; its secrets are environment variables
    /// named like the secrets.
    Stdio {
        /// The program: one word.
        command: String,
        /// Its arguments, one each.
        args: Vec<String>,
        /// A shell command that installs the server's packages, run once when the pair's
        /// sandbox is created, never per run.
        install: Option<String>,
    },
    /// A server at a URL: `https`, or `http` for localhost. The one secret it may name goes as
    /// `Authorization: Bearer <value>`.
    Http {
        /// The URL.
        url: String,
    },
}

/// One MCP server of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpServer {
    /// Its name: `a-z`, `0-9` and `-`, never `fogon`.
    pub name: String,
    /// How it is reached.
    pub transport: McpTransport,
    /// The secrets (by name) it needs; a run without one of them fails naming it.
    pub secrets: Vec<SecretName>,
    /// The tools the agent may call: exactly these, nothing else (no wildcard).
    pub tools: Vec<String>,
}

fn invalid(what: impl std::fmt::Display) -> DomainError {
    DomainError::Invalid(format!("mcp server: {what}"))
}

fn plain(text: &str, field: &str) -> Result<(), DomainError> {
    if text.is_empty() || text.chars().any(char::is_control) || text.chars().count() > MAX_MCP_TEXT
    {
        return Err(invalid(format!(
            "{field} {} must be 1 to {MAX_MCP_TEXT} characters with no control characters",
            quote(text)
        )));
    }
    Ok(())
}

/// The host of an `http://` URL's authority, without port.
fn http_host(rest: &str) -> &str {
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if let Some(v6) = authority.strip_prefix('[') {
        // `[::1]` or `[::1]:8080`
        return v6.split(']').next().unwrap_or("");
    }
    authority.split(':').next().unwrap_or("")
}

fn check_url(url: &str) -> Result<(), DomainError> {
    plain(url, "url")?;
    if url.chars().any(char::is_whitespace) || url.contains('@') {
        return Err(invalid(format!(
            "url {} has whitespace or credentials in it: secrets go by name",
            quote(url)
        )));
    }
    let ok = match (url.strip_prefix("https://"), url.strip_prefix("http://")) {
        (Some(rest), _) => !http_host(rest).is_empty(),
        (_, Some(rest)) => matches!(http_host(rest), "localhost" | "127.0.0.1" | "::1"),
        _ => false,
    };
    if ok {
        Ok(())
    } else {
        Err(invalid(format!(
            "url {} must be https (http only for localhost)",
            quote(url)
        )))
    }
}

/// Whether `install` is one shell line of a sane length.
fn valid_install(install: &str) -> bool {
    !install.is_empty()
        && install.chars().count() <= MAX_MCP_INSTALL
        && !install.chars().any(char::is_control)
}

/// Whether `name` is 1 to [`MAX_MCP_NAME`] characters of `a-z`, `0-9` and `-`, not starting or ending with `-`.
fn valid_name(name: &str) -> bool {
    (1..=MAX_MCP_NAME).contains(&name.len())
        && !name.starts_with('-')
        && !name.ends_with('-')
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

impl McpServer {
    /// Checks one declaration.
    ///
    /// # Errors
    /// [`DomainError::Invalid`] naming the field.
    pub fn validate(&self) -> Result<(), DomainError> {
        let name = &self.name;
        if name == FOGON_SERVER {
            return Err(invalid(
                "`fogon` is always present and cannot be declared, edited or removed",
            ));
        }
        if !valid_name(name) {
            return Err(invalid(format!(
                "name {} is 1 to {MAX_MCP_NAME} characters of a-z, 0-9 and '-', not starting or ending with '-'",
                quote(name)
            )));
        }
        match &self.transport {
            McpTransport::Stdio {
                command,
                args,
                install,
            } => {
                plain(command, "command")?;
                if command.chars().any(char::is_whitespace) || command.starts_with('-') {
                    return Err(invalid(format!(
                        "command {} must be one word that does not start with '-' (arguments go in args)",
                        quote(command)
                    )));
                }
                if args.len() > MAX_MCP_ARGS {
                    return Err(invalid(format!("at most {MAX_MCP_ARGS} args")));
                }
                for arg in args {
                    plain(arg, "arg")?;
                }
                if let Some(install) = install
                    && !valid_install(install)
                {
                    return Err(invalid(format!(
                        "install must be 1 to {MAX_MCP_INSTALL} characters on one line"
                    )));
                }
            }
            McpTransport::Http { url } => {
                check_url(url)?;
                if self.secrets.len() > 1 {
                    return Err(invalid(
                        "an http server takes at most one secret (sent as `Authorization: Bearer`)",
                    ));
                }
            }
        }
        if self.secrets.len() > MAX_MCP_SECRETS {
            return Err(invalid(format!("at most {MAX_MCP_SECRETS} secrets")));
        }
        let mut seen = std::collections::BTreeSet::new();
        if !self.secrets.iter().all(|s| seen.insert(s)) {
            return Err(invalid("a secret is named twice"));
        }
        if self.tools.len() > MAX_MCP_TOOLS {
            return Err(invalid(format!("at most {MAX_MCP_TOOLS} tools")));
        }
        let mut tools = std::collections::BTreeSet::new();
        for tool in &self.tools {
            let shaped = (1..=MAX_MCP_TOOL_NAME).contains(&tool.len())
                && tool
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
            if !shaped {
                return Err(invalid(format!(
                    "tool {} is 1 to {MAX_MCP_TOOL_NAME} letters, digits, '_' or '-' (name each tool; there is no wildcard)",
                    quote(tool)
                )));
            }
            if !tools.insert(tool) {
                return Err(invalid(format!("tool {} is listed twice", quote(tool))));
            }
        }
        Ok(())
    }
}

/// Checks the declaration of an agent: each server, unique names, at most [`MAX_MCP_SERVERS`].
///
/// # Errors
/// [`DomainError::Invalid`] naming the server.
pub fn validate_mcp_servers(servers: &[McpServer]) -> Result<(), DomainError> {
    if servers.len() > MAX_MCP_SERVERS {
        return Err(invalid(format!("at most {MAX_MCP_SERVERS} servers")));
    }
    let mut names = std::collections::BTreeSet::new();
    for server in servers {
        server.validate()?;
        if !names.insert(&server.name) {
            return Err(invalid(format!(
                "server {} is declared twice",
                quote(&server.name)
            )));
        }
    }
    Ok(())
}

/// The tools of each declared server, by server name: what the guard enforces.
#[must_use]
pub fn mcp_allowlist(servers: &[McpServer]) -> std::collections::BTreeMap<String, Vec<String>> {
    servers
        .iter()
        .map(|s| (s.name.clone(), s.tools.clone()))
        .collect()
}

#[cfg(test)]
#[path = "mcp_tests.rs"]
mod tests;
