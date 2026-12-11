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
        .args(["policy", "ls", "--wide"])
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
                    policy.lines().any(|line| {
                        let words: Vec<&str> = line
                            .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
                            .collect();
                        // Whole words: `fogon-a` is not `fogon-ab`.
                        words.iter().any(|w| {
                            *w == name || w.strip_prefix("sandbox:") == Some(name.as_str())
                        }) && words.contains(&rule.as_str())
                    })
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

/// A sandbox whose workspaces are not the project's own folder: created before the per-project
/// mounts, it still holds a wider one (D2: the agent of one project must not reach another's
/// checkouts).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountMismatch {
    /// The project.
    pub project: String,
    /// The sandbox's name.
    pub sandbox: String,
    /// The workspaces it was created with.
    pub found: Vec<String>,
    /// The folder it should mount: `<workspaces>/<project>`.
    pub expected: String,
}

impl MountMismatch {
    /// What to tell the person.
    #[must_use]
    pub fn message(&self) -> String {
        format!(
            "sandbox {} mounts {} instead of only {} (it predates the per-project mounts): recreate it with `fogon sandbox down --remove {}` and `fogon sandbox up {}`",
            self.sandbox,
            self.found.join(", "),
            self.expected,
            self.project,
            self.project
        )
    }
}

/// The mismatch of sandbox `name` in the output of `sbx ls --json`, when the sandbox is listed and
/// its workspaces are not exactly the project's folder (a wider one, or none of it). `None` when
/// they fit, when the sandbox is not listed or when the output is not that JSON (an unknown
/// answer never blocks).
#[must_use]
pub fn workspace_mismatch(
    listing: &str,
    name: &str,
    expected: &std::path::Path,
) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(listing).ok()?;
    let entry = value
        .as_array()?
        .iter()
        .find(|entry| entry.get("name").and_then(serde_json::Value::as_str) == Some(name))?;
    let found: Vec<String> = entry
        .get("workspaces")?
        .as_array()?
        .iter()
        .filter_map(|w| w.as_str().map(str::to_owned))
        .collect();
    let wide = found.iter().any(|w| {
        let path = std::path::Path::new(w);
        path != expected && expected.starts_with(path)
    });
    let has_own = found.iter().any(|w| std::path::Path::new(w) == expected);
    (wide || !has_own).then_some(found)
}

/// The sandboxes of `projects` that exist with a mount other than their project's folder.
#[must_use]
pub fn mount_mismatches(settings: &SandboxConfig, projects: &[String]) -> Vec<MountMismatch> {
    let Ok(listing) = sbx()
        .args(["ls", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
    else {
        return Vec::new();
    };
    let listing = String::from_utf8_lossy(&listing.stdout).into_owned();
    projects
        .iter()
        .filter_map(|project| {
            let name = settings.sandbox_name(project);
            let expected = settings.workspaces.join(project);
            workspace_mismatch(&listing, &name, &expected).map(|found| MountMismatch {
                project: project.clone(),
                sandbox: name,
                found,
                expected: expected.display().to_string(),
            })
        })
        .collect()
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    const LISTING: &str = r#"[{"name":"fogon-web","workspaces":["/h/.local/share/fogon/work"]},
        {"name":"fogon-api","workspaces":["/h/.local/share/fogon/work/api"]},
        {"name":"fogon-x","workspaces":["/h/.local/share/fogon/work/x","/h/extra"]},
        {"name":"fogon-y","workspaces":["/elsewhere"]}]"#;

    #[test]
    fn a_sandbox_with_a_wider_or_other_mount_is_a_mismatch() {
        let expected = |p: &str| Path::new("/h/.local/share/fogon/work").join(p);
        assert_eq!(
            workspace_mismatch(LISTING, "fogon-web", &expected("web")),
            Some(vec!["/h/.local/share/fogon/work".to_owned()])
        );
        assert!(workspace_mismatch(LISTING, "fogon-api", &expected("api")).is_none());
        assert!(workspace_mismatch(LISTING, "fogon-x", &expected("x")).is_none());
        assert!(workspace_mismatch(LISTING, "fogon-y", &expected("y")).is_some());
        assert!(workspace_mismatch(LISTING, "missing", &expected("m")).is_none());
        assert!(workspace_mismatch("not json", "fogon-web", &expected("web")).is_none());
    }
}
