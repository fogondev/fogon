//! What `sbx` says about the sandbox of each project, for `fogon doctor` and `fogond`'s doctor
//! (one implementation: the facts are the same wherever they are asked). Blocking: it runs `sbx`.

use std::process::{Command, Stdio};

use fogon_core::factory::application::SandboxFact;

use crate::config::{DEFAULT_GATEWAY_PORT, SandboxConfig};
use crate::sbx::gateway_rules;

/// The `sbx` program: `$FOGON_SBX` or the one on the PATH.
fn sbx() -> Command {
    let program = std::env::var("FOGON_SBX")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "sbx".to_owned());
    Command::new(program)
}

/// The facts of the sandbox of each of `projects`: whether it exists and runs, `claude --version`
/// inside it and whether the network rule that lets the agent reach the gateway is there.
///
/// # Errors
/// The reason (a message for the person) when `sbx` cannot be run.
pub fn sandbox_facts(
    settings: &SandboxConfig,
    projects: &[String],
) -> Result<Vec<SandboxFact>, String> {
    let listing = sbx()
        .arg("ls")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("sbx is not available: {error}"))?;
    let listing = String::from_utf8_lossy(&listing.stdout).into_owned();
    let policy = sbx()
        .args(["policy", "ls"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_or_else(
            |_| String::new(),
            |output| String::from_utf8_lossy(&output.stdout).into_owned(),
        );
    let rules = gateway_rules(DEFAULT_GATEWAY_PORT);
    Ok(projects
        .iter()
        .map(|project| {
            let name = settings.sandbox_name(project);
            let line = listing
                .lines()
                .find(|line| line.split_whitespace().next() == Some(name.as_str()));
            let exists = line.is_some();
            let running = line.is_some_and(|line| {
                line.split_whitespace()
                    .any(|word| word.eq_ignore_ascii_case("running"))
            });
            let claude = if running {
                claude_version(&name)
            } else {
                Err("the sandbox is not running".to_owned())
            };
            let gateway_rule = exists
                && rules.iter().all(|rule| {
                    policy
                        .lines()
                        .any(|line| line.contains(name.as_str()) && line.contains(rule.as_str()))
                });
            SandboxFact {
                project: project.clone(),
                sandbox: exists.then_some(name),
                running,
                claude,
                gateway_rule,
            }
        })
        .collect())
}

/// `claude --version` inside the sandbox, the first line.
fn claude_version(sandbox: &str) -> Result<String, String> {
    let output = sbx()
        .args(["exec", sandbox, "claude", "--version"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("sbx exec failed: {error}"))?;
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next().unwrap_or("").trim();
    if output.status.success() && !first.is_empty() {
        Ok(first.to_owned())
    } else {
        Err("claude does not answer inside the sandbox: run 'fogon sandbox build', then recreate it"
            .to_owned())
    }
}
