//! The hosts a sandbox may reach (S7, T3.6, D144): egress is denied by default and Fogón computes
//! the allowlist of a run from what the run needs, plus what the person added.
//!
//! The list is the union of
//!
//! * the provider's API hosts (the driver says which),
//! * the git host of every repository of the project, taken from its URL (`github.com` also
//!   brings `api.github.com`, which `gh` talks to),
//! * the package registries of the stack, found by the lockfiles and manifests in the checkout,
//! * the hosts of the agent's declared `http` MCP servers, and
//! * the agent's own additions (`guardrails.network.allow`, merged with the project's).
//!
//! It is pure: the same inputs give the same list, deduplicated and sorted, so a launcher can
//! compare two lists to know what changed. Wildcard patterns come through as written
//! (`*.npmjs.org`); whether a machine's `sbx` honours one is for `sbx` to say when the rule is
//! applied, and a rule it refuses fails the run closed.

use std::collections::BTreeSet;

use super::{HostPattern, McpServer, McpTransport};

/// What the allowlist is computed from.
#[derive(Debug, Clone, Copy, Default)]
pub struct EgressInputs<'a> {
    /// The hosts of the provider's API, from its driver.
    pub provider_hosts: &'a [String],
    /// The URLs of the project's repositories.
    pub repo_urls: &'a [String],
    /// The file names found in the checkout (base names only: `Cargo.lock`, `pnpm-lock.yaml`).
    pub stack_files: &'a [String],
    /// The MCP servers of the agent (`fogon` is never among them).
    pub mcp_servers: &'a [McpServer],
    /// The additions of the agent and its project (`guardrails.network.allow`).
    pub additions: &'a [HostPattern],
}

/// The host of a git remote URL: `https://github.com/o/r.git`, `ssh://git@host:22/o/r`,
/// `git@github.com:o/r.git`. Lowercased; none when the URL has no host (a local path).
#[must_use]
pub fn git_host(url: &str) -> Option<String> {
    let rest = match url.split_once("://") {
        Some((_, rest)) => rest,
        // scp-like: `user@host:path`; a plain path or a Windows drive has no host here.
        None if url.contains('@') && url.contains(':') && !url.starts_with('/') => url,
        None => return None,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = if url.contains("://") {
        authority
    } else {
        authority.split(':').next().unwrap_or("")
    };
    let host = authority.rsplit('@').next().unwrap_or("");
    let host = if let Some(v6) = host.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        host.split(':').next().unwrap_or("")
    };
    let host = host.to_ascii_lowercase();
    let plain = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.')
        && host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.');
    plain.then_some(host)
}

/// The package registries a checkout needs, from the names of its files.
#[must_use]
pub fn registry_hosts(stack_files: &[String]) -> BTreeSet<String> {
    let mut hosts = BTreeSet::new();
    for file in stack_files {
        let found: &[&str] = match file.as_str() {
            "package.json"
            | "package-lock.json"
            | "npm-shrinkwrap.json"
            | "pnpm-lock.yaml"
            | "yarn.lock"
            | ".npmrc" => &["registry.npmjs.org"],
            "Cargo.toml" | "Cargo.lock" => &["crates.io", "index.crates.io", "static.crates.io"],
            "requirements.txt" | "pyproject.toml" | "Pipfile" | "Pipfile.lock" | "poetry.lock"
            | "uv.lock" | "setup.py" => &["pypi.org", "files.pythonhosted.org"],
            "go.mod" | "go.sum" => &["proxy.golang.org", "sum.golang.org"],
            _ => &[],
        };
        hosts.extend(found.iter().map(|host| (*host).to_owned()));
    }
    hosts
}

/// The host of an `https` MCP server; none for `stdio` and for a loopback `http` one, which
/// never leaves the machine.
fn mcp_host(server: &McpServer) -> Option<String> {
    let McpTransport::Http { url } = &server.transport else {
        return None;
    };
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = authority
        .split(':')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// The allowlist of a run: deterministic, deduplicated and sorted.
#[must_use]
pub fn egress_allowlist(inputs: &EgressInputs<'_>) -> Vec<String> {
    let mut hosts: BTreeSet<String> = inputs.provider_hosts.iter().cloned().collect();
    for url in inputs.repo_urls {
        if let Some(host) = git_host(url) {
            if host == "github.com" {
                hosts.insert("api.github.com".to_owned());
            }
            hosts.insert(host);
        }
    }
    hosts.extend(registry_hosts(inputs.stack_files));
    hosts.extend(inputs.mcp_servers.iter().filter_map(mcp_host));
    hosts.extend(inputs.additions.iter().map(|host| host.as_str().to_owned()));
    // Whatever was derived from a URL or a driver goes through the same check as a person's
    // addition: a name `sbx` could take for an option, or anything odd, never gets to it.
    hosts
        .into_iter()
        .filter_map(|host| HostPattern::new(&host).ok())
        .map(|host| host.as_str().to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
