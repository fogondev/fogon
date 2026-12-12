//! The ticket's working directory, prepared outside the agent's isolation (D70, D127). The logic
//! of the old `fogon prepare-run` hook, now a step of the runtime: clone each project repository
//! the directory lacks into a private staging area and move it in with one `rename`, so the agent
//! never has to write `.git/config` or `.git/hooks`, which its sandbox protects.

use std::collections::BTreeMap;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use async_trait::async_trait;
use fogon_core::shared::domain::check_repo_url;
use fogon_core::work::domain::{AgentName, ConversationId, TicketKey};
use fogon_core::work::runtime::{Workspace, WorkspaceError, talk_workdir, workdir_for};

/// A staging copy this much older belongs to no running clone (CISO Q3).
const STALE_AFTER: Duration = Duration::from_secs(600);

/// `<dir>`, created (mode 0700) when missing, and checked to be a private real directory.
///
/// # Errors
/// A message naming the directory and why it cannot be used.
pub fn private_dir(dir: &Path) -> Result<(), String> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .map_err(|e| format!("cannot create {}: {}", dir.display(), e.kind()))?;
    let meta = std::fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
    if !meta.is_dir() || meta.permissions().mode() & 0o077 != 0 {
        return Err(format!("{} is not a private directory", dir.display()));
    }
    remove_stale(dir);
    Ok(())
}

/// Removes the staging copies of clones that a timeout killed; younger ones may be in use.
fn remove_stale(staging: &Path) {
    let Ok(entries) = std::fs::read_dir(staging) else {
        return;
    };
    for entry in entries.flatten() {
        let age = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok());
        if age.is_some_and(|age| age > STALE_AFTER) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// The directory a clone of `url` goes into: its last path segment without `.git`, a plain name.
///
/// # Errors
/// A message when the URL is not an accepted repository URL or has no plain directory name.
pub fn clone_name(url: &str) -> Result<&str, String> {
    check_repo_url(url).map_err(str::to_owned)?;
    let last = url
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let name = last.strip_suffix(".git").unwrap_or(last);
    let plain = !name.is_empty()
        && !name.starts_with(['.', '-'])
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if plain {
        Ok(name)
    } else {
        Err(format!("no plain directory name in {url}"))
    }
}

/// Clones `url` into `dir` unless its directory exists; the new clone's path when it cloned.
/// git writes only under `staging`; the finished clone enters `dir` with one `rename`, which
/// never follows a link that took the target's place. `git_env` is set for git alone.
///
/// # Errors
/// A one-line reason (the URL is refused, git failed, the move failed).
pub fn clone_missing(
    dir: &Path,
    staging: &Path,
    url: &str,
    git_env: &[(String, String)],
) -> Result<Option<PathBuf>, String> {
    let target = dir.join(clone_name(url)?);
    // `symlink_metadata`: a dangling link is something the agent put there, too.
    if std::fs::symlink_metadata(&target).is_ok() {
        return Ok(None);
    }
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let built = staging.join(format!("{}-{nanos}", std::process::id()));
    let result = clone(url, &built, git_env).and_then(|()| {
        std::fs::rename(&built, &target)
            .map_err(|e| format!("cannot move the clone into place: {}", e.kind()))
    });
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&built);
    }
    result.map(|()| Some(target))
}

/// `git clone` into `into`, which must not exist; an empty template: no sample hooks, nothing
/// from `init.templateDir`.
fn clone(url: &str, into: &Path, git_env: &[(String, String)]) -> Result<(), String> {
    let output = Command::new("git")
        .args(["clone", "--quiet", "--template=", "--", url])
        .arg(into)
        .current_dir("/")
        .envs(git_env.iter().map(|(k, v)| (k, v)))
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("cannot run git: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let reason = String::from_utf8_lossy(&output.stderr);
        Err(reason
            .lines()
            .last()
            .unwrap_or("git clone failed")
            .to_owned())
    }
}

/// Puts the checkout at `clone_dir` on the default branch of its origin, fetched now: the
/// conversation reads what is on the default branch today. Git runs with the repository's hooks,
/// file-system monitor and external transports switched off at command-line scope, so nothing in
/// the checkout's own configuration runs.
fn refresh_default_branch(clone_dir: &Path, git_env: &[(String, String)]) -> Result<(), String> {
    let git = |args: &[&str]| -> Result<(), String> {
        let output = Command::new("git")
            .args([
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "core.fsmonitor=false",
                "-c",
                "protocol.ext.allow=never",
            ])
            .arg("-C")
            .arg(clone_dir)
            .args(args)
            .envs(git_env.iter().map(|(k, v)| (k, v)))
            .env("GIT_TERMINAL_PROMPT", "0")
            .stdin(Stdio::null())
            .output()
            .map_err(|e| format!("cannot run git: {e}"))?;
        if output.status.success() {
            Ok(())
        } else {
            let reason = String::from_utf8_lossy(&output.stderr);
            Err(reason.lines().last().unwrap_or("git failed").to_owned())
        }
    };
    git(&["fetch", "--quiet", "--prune", "origin"])?;
    // The remote's default branch can move: ask which it is now; keep the last answer when the
    // remote does not say.
    let _ = git(&["remote", "set-head", "origin", "--auto"]);
    git(&[
        "checkout",
        "--quiet",
        "--force",
        "--detach",
        "refs/remotes/origin/HEAD",
    ])
}

/// The runtime's workspace: `<root>/work/<project>/<KEY>/`, with the project's repositories
/// cloned into it.
#[derive(Debug, Clone)]
pub struct GitWorkspace {
    root: PathBuf,
    /// Shared between clones: the repositories a project clones, which a claim updates (D133:
    /// the orchestrator owns them, so a project changed by `fogon sync` is cloned right).
    repos: std::sync::Arc<std::sync::Mutex<BTreeMap<String, Vec<String>>>>,
    git_env: Vec<(String, String)>,
}

impl GitWorkspace {
    /// A workspace under `root`; `repos` maps each project to the repository URLs to clone.
    #[must_use]
    pub fn new(root: PathBuf, repos: BTreeMap<String, Vec<String>>) -> Self {
        Self {
            root,
            repos: std::sync::Arc::new(std::sync::Mutex::new(repos)),
            git_env: Vec::new(),
        }
    }

    /// The repositories `project` clones now.
    #[must_use]
    pub fn repos_of(&self, project: &str) -> Vec<String> {
        self.repos.lock().map_or_else(
            |_| Vec::new(),
            |repos| repos.get(project).cloned().unwrap_or_default(),
        )
    }

    /// Sets the repositories `project` clones; the next `prepare` uses them.
    pub fn set_repos(&self, project: &str, urls: Vec<String>) {
        if let Ok(mut repos) = self.repos.lock() {
            repos.insert(project.to_owned(), urls);
        }
    }

    /// Sets variables for git alone (`GIT_CONFIG_GLOBAL`, say).
    #[must_use]
    pub fn with_git_env(mut self, env: Vec<(String, String)>) -> Self {
        self.git_env = env;
        self
    }

    /// The private staging area, on the same filesystem as the workspaces.
    #[must_use]
    pub fn staging(&self) -> PathBuf {
        self.root.join(".staging")
    }

    /// The directory of a conversation: every repository of the project cloned when missing and
    /// then fetched, with its default branch checked out (never a ticket's branch).
    fn prepare_talk_blocking(
        &self,
        project: &str,
        agent: Option<&AgentName>,
        conversation: &ConversationId,
    ) -> Result<PathBuf, String> {
        let plain = |name: &str| {
            !name.is_empty()
                && !name.starts_with('.')
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        };
        if !plain(project) || !plain(conversation.as_str()) {
            return Err(format!("{project:?} is not a plain project name"));
        }
        let dir = talk_workdir(&self.root, project, agent, conversation);
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {}", dir.display(), e.kind()))?;
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {}", dir.display(), e.kind()))?;
        let staging = self.staging();
        private_dir(&staging)?;
        let staging = staging
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {}", staging.display(), e.kind()))?;
        let mut notes = Vec::new();
        for url in self.repos_of(project) {
            let step = clone_missing(&dir, &staging, &url, &self.git_env).and_then(|_| {
                let target = dir.join(clone_name(&url)?);
                // A link where the clone goes is something else's: it is left alone.
                if std::fs::symlink_metadata(&target).is_ok_and(|m| m.is_dir()) {
                    refresh_default_branch(&target, &self.git_env)
                } else {
                    Ok(())
                }
            });
            if let Err(reason) = step {
                notes.push(format!("{url} not ready: {reason}"));
            }
        }
        if notes.is_empty() {
            Ok(dir)
        } else {
            Err(notes.join("; "))
        }
    }

    fn prepare_blocking(
        &self,
        project: &str,
        agent: Option<&AgentName>,
        ticket: &TicketKey,
    ) -> Result<PathBuf, String> {
        let plain = |name: &str| {
            !name.is_empty()
                && !name.starts_with('.')
                && name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
        };
        if !plain(project) {
            return Err(format!("{project:?} is not a plain project name"));
        }
        // Each agent of a ticket works in its own directory (T2.2); an agent name is already
        // plain (lowercase letters, digits and dashes).
        let dir = workdir_for(&self.root, project, agent, ticket);
        if agent.is_some() {
            // A ticket's directory from before agents moves to the first agent that prepares it
            // (migration 27 gave every such ticket its project's default agent), so the upgrade
            // leaves no work in progress behind.
            let legacy = workdir_for(&self.root, project, None, ticket);
            if !dir.exists() && is_legacy(&legacy) {
                if let Some(parent) = dir.parent() {
                    std::fs::create_dir_all(parent)
                        .map_err(|e| format!("cannot create {}: {}", parent.display(), e.kind()))?;
                }
                std::fs::rename(&legacy, &dir)
                    .map_err(|e| format!("cannot move {}: {}", legacy.display(), e.kind()))?;
            }
        }
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("cannot create {}: {}", dir.display(), e.kind()))?;
        let dir = dir
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {}", dir.display(), e.kind()))?;
        let staging = self.staging();
        private_dir(&staging)?;
        let staging = staging
            .canonicalize()
            .map_err(|e| format!("cannot resolve {}: {}", staging.display(), e.kind()))?;
        let mut notes = Vec::new();
        let urls = self.repos.lock().map_or_else(
            |_| Vec::new(),
            |repos| repos.get(project).cloned().unwrap_or_default(),
        );
        for url in &urls {
            if let Err(reason) = clone_missing(&dir, &staging, url, &self.git_env) {
                notes.push(format!("{url} not cloned: {reason}"));
            }
        }
        if notes.is_empty() {
            Ok(dir)
        } else {
            Err(notes.join("; "))
        }
    }
}

/// Whether `dir` is a ticket directory of the layout from before agents: a real directory, never
/// a link (a link is left alone, like a link where a clone goes).
fn is_legacy(dir: &std::path::Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|meta| meta.is_dir())
}

/// The most entries of a checkout looked at when it is scanned for its stack.
const MAX_SCANNED: usize = 4_000;

/// The names of the files at the top of `dir` and of each folder in it (the clones of the
/// project's repositories sit one level down), without entering `.git`, `node_modules`, `target`
/// or a link. Names only: no file is opened.
fn scan_stack_files(dir: &std::path::Path) -> Vec<String> {
    let mut names = std::collections::BTreeSet::new();
    let mut seen = 0;
    let mut folders = vec![(dir.to_owned(), 0)];
    while let Some((folder, depth)) = folders.pop() {
        let Ok(entries) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            seen += 1;
            if seen > MAX_SCANNED {
                return names.into_iter().collect();
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let name = entry.file_name().to_string_lossy().into_owned();
            if kind.is_file() {
                names.insert(name);
            } else if kind.is_dir()
                && depth < 1
                && !matches!(name.as_str(), ".git" | "node_modules" | "target")
            {
                folders.push((entry.path(), depth + 1));
            }
        }
    }
    names.into_iter().collect()
}

#[async_trait]
impl Workspace for GitWorkspace {
    fn stack_files(&self, dir: &std::path::Path) -> Vec<String> {
        scan_stack_files(dir)
    }

    async fn prepare(&self, project: &str, ticket: &TicketKey) -> Result<PathBuf, WorkspaceError> {
        self.prepare_for(project, None, ticket).await
    }

    async fn prepare_for(
        &self,
        project: &str,
        agent: Option<&AgentName>,
        ticket: &TicketKey,
    ) -> Result<PathBuf, WorkspaceError> {
        let this = self.clone();
        let (project, agent, ticket) = (project.to_owned(), agent.cloned(), ticket.clone());
        tokio::task::spawn_blocking(move || {
            this.prepare_blocking(&project, agent.as_ref(), &ticket)
        })
        .await
        .map_err(|e| WorkspaceError(e.to_string()))?
        .map_err(WorkspaceError)
    }

    async fn prepare_talk(
        &self,
        project: &str,
        agent: Option<&AgentName>,
        conversation: &ConversationId,
    ) -> Result<PathBuf, WorkspaceError> {
        let this = self.clone();
        let (project, agent, conversation) =
            (project.to_owned(), agent.cloned(), conversation.clone());
        tokio::task::spawn_blocking(move || {
            this.prepare_talk_blocking(&project, agent.as_ref(), &conversation)
        })
        .await
        .map_err(|e| WorkspaceError(e.to_string()))?
        .map_err(WorkspaceError)
    }
}
