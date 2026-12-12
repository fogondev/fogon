//! What `sbx` says about the sandboxes of Fogón, for `fogon doctor` and `fogond`'s doctor (one
//! implementation: the facts are the same wherever they are asked). Blocking: it runs `sbx`.
//!
//! Since D149 the runtime makes one sandbox per (workspace, agent, project) on demand; the facts
//! are the template, the mounts of each existing sandbox with the prefix and the old per-project
//! ones nothing uses any more.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use fogon_core::factory::application::{SandboxFact, SandboxFacts};

use crate::config::SandboxConfig;
use crate::sandbox_pool::mounts_only_its_project;

/// The `sbx` program (`crate::sbx_program`).
fn sbx() -> Command {
    Command::new(crate::sbx_program())
}

/// Whether `name` (without `prefix`) is the name of a pair sandbox: it ends in `-` and the 12 hex
/// characters of the hash (`sandbox_name::pair_sandbox_name`). Anything else under the prefix is an
/// old per-project sandbox.
#[must_use]
pub fn is_pair_name(prefix: &str, name: &str) -> bool {
    let Some(rest) = name.strip_prefix(prefix) else {
        return false;
    };
    rest.rsplit_once('-').is_some_and(|(_, hash)| {
        hash.len() == 12 && hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// A sandbox in the output of `sbx ls --json`: its name and the host folders it mounts (a `:ro`
/// suffix is dropped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSandbox {
    /// Its name.
    pub name: String,
    /// The host folders it mounts.
    pub mounts: Vec<PathBuf>,
}

/// The sandboxes of `sbx ls --json`; `None` when the output is not that JSON.
#[must_use]
pub fn parse_listing(listing: &str) -> Option<Vec<ListedSandbox>> {
    let value: serde_json::Value = serde_json::from_str(listing).ok()?;
    Some(
        value
            .as_array()?
            .iter()
            .filter_map(|entry| {
                let name = entry.get("name")?.as_str()?.to_owned();
                let mounts = entry
                    .get("workspaces")
                    .and_then(serde_json::Value::as_array)
                    .map_or_default(|all| {
                        all.iter()
                            .filter_map(|w| w.as_str())
                            .map(|w| PathBuf::from(w.split(':').next().unwrap_or(w)))
                            .collect()
                    });
                Some(ListedSandbox { name, mounts })
            })
            .collect(),
    )
}

/// `sbx ls --json`, whole.
///
/// # Errors
/// The reason (a message for the person) when `sbx` cannot be run.
pub fn sbx_listing() -> Result<String, String> {
    let output = sbx()
        .args(["ls", "--json"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|error| format!("sbx is not available: {error}"))?;
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether `sbx template ls` lists `template` (`repository:tag`).
#[must_use]
pub fn template_present(listing: &str, template: &str) -> bool {
    let (repo, tag) = template.split_once(':').unwrap_or((template, "latest"));
    listing
        .lines()
        .any(|line| line.contains(repo) && line.split_whitespace().nth(1) == Some(tag))
}

/// What is wrong with the mounts of the pair sandbox `name`: the folder of its project (the one
/// folder it mounts under `root`) must be the only one it mounts of the projects. `None` when it
/// is, or when its mounts cannot be told apart from a good one.
#[must_use]
pub fn pair_mount_problem(listing: &str, name: &str, root: &Path) -> Option<String> {
    let own = parse_listing(listing)
        .and_then(|all| all.into_iter().find(|s| s.name == name))
        .and_then(|s| s.mounts.into_iter().find(|m| m.parent() == Some(root)));
    // With no project folder at all the strict check names the sandbox's mounts as the problem.
    let expected = own.unwrap_or_else(|| root.join("?"));
    mounts_only_its_project(listing, name, &expected).err()
}

/// The facts of the sandboxes: the template and every sandbox with the prefix.
///
/// # Errors
/// The reason (a message for the person) when `sbx` cannot be run.
pub fn sandbox_facts(settings: &SandboxConfig) -> Result<SandboxFacts, String> {
    let listing = sbx_listing()?;
    let templates = sbx()
        .args(["template", "ls"])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_or_else(
            |_| String::new(),
            |output| String::from_utf8_lossy(&output.stdout).into_owned(),
        );
    let sandboxes = parse_listing(&listing)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|sandbox| {
            let rest = sandbox.name.strip_prefix(&settings.prefix)?;
            Some(if is_pair_name(&settings.prefix, &sandbox.name) {
                SandboxFact::Pair {
                    problem: pair_mount_problem(&listing, &sandbox.name, &settings.workspaces),
                    name: sandbox.name,
                }
            } else {
                SandboxFact::Legacy {
                    project: rest.to_owned(),
                    name: sandbox.name,
                }
            })
        })
        .collect();
    Ok(SandboxFacts {
        template: settings.template.clone(),
        template_present: template_present(&templates, &settings.template),
        sandboxes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "/h/work";

    #[test]
    fn pair_names_end_in_a_twelve_hex_hash() {
        assert!(is_pair_name(
            "fogon-",
            "fogon-default-claude-web-0123456789ab"
        ));
        assert!(!is_pair_name("fogon-", "fogon-web"));
        assert!(!is_pair_name(
            "fogon-",
            "other-default-claude-web-0123456789ab"
        ));
        assert!(!is_pair_name("fogon-", "fogon-web-0123456789"));
    }

    #[test]
    fn a_pair_sandbox_must_mount_only_its_projects_folder() {
        let listing = r#"[{"name":"a","workspaces":["/h/work/web"]},
            {"name":"b","workspaces":["/h/work/web","/h/work/api"]},
            {"name":"c","workspaces":["/h/work"]},
            {"name":"d","workspaces":["/elsewhere"]},
            {"name":"e","workspaces":["/h/work/web:ro"]}]"#;
        let root = Path::new(ROOT);
        assert!(pair_mount_problem(listing, "a", root).is_none());
        assert!(pair_mount_problem(listing, "e", root).is_none());
        for bad in ["b", "c", "d", "missing"] {
            assert!(pair_mount_problem(listing, bad, root).is_some(), "{bad}");
        }
        assert!(pair_mount_problem("not json", "a", root).is_some());
    }

    #[test]
    fn the_template_is_found_by_repository_and_tag() {
        let out = "REPOSITORY TAG\nfogon-sandbox dev\n";
        assert!(template_present(out, "fogon-sandbox:dev"));
        assert!(!template_present(out, "fogon-sandbox:other"));
    }
}
