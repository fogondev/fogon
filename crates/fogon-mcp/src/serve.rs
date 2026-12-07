//! Start-up of `fogon-mcp serve`: validate the flags, then speak MCP on stdio.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use fogon_core::memory::domain::RoleId;
use fogon_core::shared::domain::Name;
use fogon_markdown_memory::MarkdownMemory;
use rmcp::ServiceExt;

use crate::ServeArgs;
use crate::server::MemoryServer;

/// Why the server did not run.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    /// A flag is invalid: exit 2 before speaking MCP.
    Usage(String),
    /// The server failed while running: exit 1.
    Runtime(String),
}

impl Failure {
    pub(crate) fn message(&self) -> &str {
        match self {
            Self::Usage(m) | Self::Runtime(m) => m,
        }
    }

    pub(crate) fn exit_code(&self) -> u8 {
        match self {
            Self::Usage(_) => 2,
            Self::Runtime(_) => 1,
        }
    }
}

/// The validated command line.
#[derive(Debug)]
pub(crate) struct Settings {
    pub(crate) role: RoleId,
    pub(crate) agent: Name,
    pub(crate) memory: PathBuf,
    /// Read from part B on.
    #[allow(dead_code)]
    pub(crate) project_dir: PathBuf,
}

/// Check every flag; nothing is read from the environment but the current directory.
pub(crate) fn validate(args: &ServeArgs) -> Result<Settings, Failure> {
    let role: RoleId =
        args.role
            .parse()
            .map_err(|e: fogon_core::memory::domain::InvalidRoleId| {
                Failure::Usage(format!("--role: {e}"))
            })?;
    let agent: Name = args
        .agent
        .parse()
        .map_err(|e| Failure::Usage(format!("--agent: {e}")))?;
    let memory = std::fs::canonicalize(&args.memory)
        .map_err(|e| Failure::Usage(format!("--memory {}: {}", args.memory.display(), e.kind())))?;
    if !is_git_working_copy(&memory) {
        return Err(Failure::Usage(format!(
            "--memory {}: not the top of a git working copy",
            memory.display()
        )));
    }
    if !memory
        .join("roles")
        .join(role.as_str())
        .join("MEMORY.md")
        .is_file()
    {
        return Err(Failure::Usage(format!(
            "--role {role}: no roles/{role}/MEMORY.md in the memory repo"
        )));
    }
    let project_dir = match &args.project_dir {
        Some(dir) => dir.clone(),
        None => std::env::current_dir()
            .map_err(|e| Failure::Usage(format!("current directory: {}", e.kind())))?,
    };
    Ok(Settings {
        role,
        agent,
        memory,
        project_dir,
    })
}

/// `git -C <path> rev-parse --show-toplevel` equals the canonical path.
fn is_git_working_copy(path: &Path) -> bool {
    let Ok(output) = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--show-toplevel"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
    else {
        return false;
    };
    output.status.success()
        && std::str::from_utf8(&output.stdout)
            .ok()
            .and_then(|top| std::fs::canonicalize(top.trim()).ok())
            .is_some_and(|top| top == path)
}

/// Validate the flags and serve MCP on stdin and stdout until the client closes them.
pub(crate) fn run(args: &ServeArgs) -> Result<(), Failure> {
    let settings = validate(args)?;
    // Stdio needs no I/O driver, and with one a build that unifies tokio's `signal` feature (the
    // workspace builds `fogond` too) opens a socket pair: this process must never hold a socket.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .map_err(|e| Failure::Runtime(format!("runtime: {e}")))?;
    runtime.block_on(async {
        let memory =
            Arc::new(MarkdownMemory::new(&settings.memory).with_project_dir(&settings.project_dir));
        let server = MemoryServer::new(settings.role, &settings.agent, memory);
        let running = server
            .serve(rmcp::transport::stdio())
            .await
            .map_err(|e| Failure::Runtime(format!("start: {e}")))?;
        running
            .waiting()
            .await
            .map(|_| ())
            .map_err(|e| Failure::Runtime(format!("serve: {e}")))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(role: &str, agent: &str, memory: &Path) -> ServeArgs {
        ServeArgs {
            role: role.into(),
            agent: agent.into(),
            memory: memory.into(),
            project_dir: None,
        }
    }

    fn git_repo_with_role(role: &str) -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(["init", "-q"])
            .status()
            .unwrap();
        assert!(status.success());
        let role_dir = dir.path().join("roles").join(role);
        std::fs::create_dir_all(&role_dir).unwrap();
        std::fs::write(role_dir.join("MEMORY.md"), "# x\n").unwrap();
        dir
    }

    #[test]
    fn accepts_valid_flags() {
        let dir = git_repo_with_role("architect");
        let settings = validate(&args("architect", "arch-1", dir.path())).unwrap();
        assert_eq!(settings.role.as_str(), "architect");
        assert_eq!(settings.agent.as_str(), "arch-1");
    }

    #[test]
    fn refuses_bad_flags_with_one_line_and_exit_2() {
        let dir = git_repo_with_role("architect");
        let plain = tempfile::tempdir().unwrap();
        let cases = [
            (args("Architect", "a", dir.path()), "--role"),
            (
                args("developer", "a", dir.path()),
                "roles/developer/MEMORY.md",
            ),
            (args("architect", "Bad Name", dir.path()), "--agent"),
            (args("architect", "a", &dir.path().join("nope")), "--memory"),
            (args("architect", "a", plain.path()), "git working copy"),
            (
                args("architect", "a", &dir.path().join("roles")),
                "git working copy",
            ),
        ];
        for (case, needle) in cases {
            let failure = validate(&case).unwrap_err();
            assert_eq!(failure.exit_code(), 2);
            assert!(failure.message().contains(needle), "{failure:?}");
            assert!(!failure.message().contains('\n'));
        }
    }
}
