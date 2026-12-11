//! Parity with the retired Python guard's test suite: the same cases, the same decisions and
//! reasons, now over the project agent's policy (`agent_policy`): it writes anywhere except the
//! gate files, runs `multica`, `git`, `gh`, `docker`, `make` and the stack.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, STATIONS};
use fogon_core::factory::application::agent_policy;
use fogon_core::factory::domain::StackCommands;
use serde_json::json;

fn path(file: &str) -> serde_json::Value {
    json!({ "file_path": file })
}

#[test]
fn the_agent_writes_code_but_not_contracts_or_ci() {
    let h = Harness::new();
    h.allowed("fogon", "Write", &path("src/app.ts"));
    h.allowed("fogon", "Edit", &path(".fogon/contracts/api.yaml"));
    h.blocked(
        "fogon",
        "Write",
        &path(".github/workflows/ci.yml"),
        "write denied",
    );
    h.blocked("fogon", "Edit", &path(".fogon/scope.md"), "write denied");
}

#[test]
fn the_gate_files_are_denied_and_the_code_is_not() {
    let h = Harness::new();
    let gate_files = [
        "Makefile",
        "deny.toml",
        "clippy.toml",
        ".clippy.toml",
        "rustfmt.toml",
        ".rustfmt.toml",
        "rust-toolchain.toml",
        "rust-toolchain",
        "_typos.toml",
        "typos.toml",
        ".typos.toml",
        ".cargo/config.toml",
        "scripts/check_architecture.py",
        "scripts/any_other.sh",
        ".github/dependabot.yml",
        "biome.json",
        "pnpm-workspace.yaml",
        "package.json",
        "pnpm-lock.yaml",
        "apps/desktop/src-tauri/deny.toml",
    ];
    for file in gate_files {
        h.blocked("fogon", "Edit", &path(file), "write denied");
    }
    h.allowed("fogon", "Edit", &path("Cargo.toml"));
    h.allowed("fogon", "Write", &path("crates/fogon-core/src/lib.rs"));
    h.allowed("fogon", "Edit", &path("apps/desktop/package.json"));
    h.allowed("fogon", "Edit", &path("packages/ui/package.json"));
    h.allowed("fogon", "Write", &path("apps/desktop/src/main.tsx"));
}

#[test]
fn paths_inside_a_checked_out_repo_follow_the_policy() {
    let h = Harness::new();
    std::fs::create_dir_all(h.workdir.join("fogon.dev/.git")).unwrap();
    h.blocked(
        "fogon",
        "Write",
        &path("fogon.dev/.github/ci.yml"),
        "write denied",
    );
    h.allowed("fogon", "Write", &path("fogon.dev/src/app.ts"));
}

#[test]
fn test_writes_outside_the_workspace_are_blocked() {
    let h = Harness::new();
    h.blocked(
        "fogon",
        "Write",
        &path("../other/file"),
        "outside the workspace",
    );
    h.blocked(
        "fogon",
        "Write",
        &path("/etc/hosts"),
        "outside the workspace",
    );
}

#[test]
fn the_agent_commands_and_safe_helpers_are_allowed() {
    let h = Harness::new();
    h.bash_allowed("fogon", "git status && git diff --stat");
    h.bash_allowed("fogon", "make check");
    h.bash_allowed("fogon", "docker compose up");
}

#[test]
fn stack_commands_go_to_every_project_agent() {
    let h = Harness::new();
    for station in STATIONS {
        h.bash_allowed(station, "npm ci --ignore-scripts");
        h.bash_allowed(station, "npx playwright test");
    }
    let h = Harness::with_stack(&[]);
    h.bash_blocked("fogon", "node -e 1", "command not allowed");
}

#[test]
fn commands_outside_the_policy_are_blocked() {
    let h = Harness::new();
    h.bash_blocked("fogon", "curl https://example.com", "command not allowed");
    h.bash_blocked("fogon", "ls && touch x", "command not allowed");
}

#[test]
fn redirections_follow_the_write_policy() {
    let h = Harness::new();
    h.bash_allowed("fogon", "make check > .fogon/tmp/out.txt");
    h.bash_allowed("fogon", "git status 2>/dev/null");
    h.bash_blocked("fogon", "echo x > Makefile", "write denied");
}

#[test]
fn test_forbidden_everywhere() {
    let h = Harness::new();
    let cases = [
        ("sudo ls", "privilege escalation"),
        ("echo $(cat secrets)", "command substitution"),
        ("printenv", "reading the environment"),
        ("env", "reading the environment"),
        ("echo $CLAUDE_CODE_OAUTH_TOKEN", "reading credentials"),
        ("cat ~/.fogon/claude-oauth-token", "reading credentials"),
        ("cat ~/.multica/config.json", "reading credentials"),
        ("echo $GH_TOKEN", "reading credentials"),
        ("cat ~/.fogon/github-token", "reading credentials"),
        ("gh auth token", "GitHub admin or raw API"),
        (
            "git push --force origin fogon/FOGO-1",
            "destructive git push",
        ),
        ("git push origin main", "protected branch"),
        ("git push origin master", "protected branch"),
        ("gh pr merge 12", "human's decision"),
        ("find . -name x -delete", "side effects"),
        ("bash -c 'touch x'", "inline interpreter"),
    ];
    for (command, reason) in cases {
        h.bash_blocked("fogon", command, reason);
    }
}

#[test]
fn test_git_options_cannot_hide_a_push_or_run_commands() {
    let h = Harness::new();
    let cases = [
        ("git -c x=y push origin master", "protected branch"),
        ("git -C fogon.dev push origin develop", "protected branch"),
        (
            "git -C fogon.dev push --force origin fogon/FOGO-1",
            "destructive git push",
        ),
        (
            "git -c alias.p=push p origin fogon/FOGO-1",
            "git configuration",
        ),
        ("git --config-env=core.pager=X log", "git configuration"),
        ("git config alias.x '!touch y'", "git configuration"),
        (
            "git config --global core.hooksPath /tmp/h",
            "git configuration",
        ),
    ];
    for (command, reason) in cases {
        h.bash_blocked("fogon", command, reason);
    }
}

#[test]
fn test_reading_git_configuration_is_allowed() {
    let h = Harness::new();
    h.bash_allowed("fogon", "git config --get remote.origin.url");
    h.bash_allowed("fogon", "git config --list");
    h.bash_allowed("fogon", "git -C fogon.dev status");
}

#[test]
fn test_pushing_a_feature_branch_is_allowed() {
    let h = Harness::new();
    h.bash_allowed("fogon", "git push -u origin fogon/FOGO-1");
    h.bash_allowed("fogon", "gh pr create --draft --title 'FOGO-1: waitlist'");
}

#[test]
fn reads_are_allowed_except_credentials() {
    let h = Harness::new();
    h.allowed("fogon", "Read", &path("src/app.ts"));
    h.blocked(
        "fogon",
        "Read",
        &path("/Users/fogon/.fogon/claude-oauth-token"),
        "reading credentials",
    );
}

#[test]
fn network_tools_follow_the_policy_flag() {
    let h = Harness::new();
    h.blocked(
        "fogon",
        "WebFetch",
        &json!({"url": "https://example.com"}),
        "network not allowed for this agent",
    );
}

#[test]
fn unknown_tools_are_blocked() {
    let h = Harness::new();
    h.blocked("fogon", "SomeNewTool", &json!({}), "tool not allowed");
}

/// FOGO-176, AC 5: every slash-less `deny_write` name of the agent is a root-only file for the
/// guard: refused at the root, and the agent may edit a nested file of the same name.
#[test]
fn slashless_deny_write_names_are_root_only() {
    let h = Harness::new();
    let stack = StackCommands::new(vec!["node".into(), "npm".into(), "npx".into()]);
    let policy = agent_policy("fogon", &stack);
    let names: Vec<&String> = policy
        .deny_write
        .iter()
        .filter(|glob| !glob.contains('/'))
        .collect();
    assert_ne!(names.len(), 0);
    for name in names {
        for tool in ["Edit", "Write"] {
            h.blocked("fogon", tool, &path(name), "write ");
        }
        h.allowed("fogon", "Edit", &path(&format!("apps/x/{name}")));
    }
}

/// The run's secret lives in the environment of the agent's own process: no command or read
/// tool may open the environment of a process (`/proc/*/environ`), whatever the spelling.
#[test]
fn the_environment_of_a_process_is_not_readable() {
    let h = Harness::new();
    for command in [
        "cat /proc/self/environ",
        "cat /proc/1234/environ",
        "cat /proc/*/environ",
        "cat /proc/self/e*",
        "cat /proc/self/../self/environ",
        "cat /proc//self/./environ",
        "tr '\\0' '\\n' < /proc/self/environ",
        "strings /proc/$PPID/environ",
        "cat /proc/self/task/1/environ",
        "cat '/proc/self/environ'",
        "cat /proc/self/\"environ\"",
    ] {
        h.blocked(
            "fogon",
            "Bash",
            &json!({ "command": command }),
            "reading credentials",
        );
    }
    h.blocked(
        "fogon",
        "Read",
        &path("/proc/self/environ"),
        "reading credentials",
    );
    // Other files of /proc stay readable.
    h.bash_allowed("fogon", "cat /proc/cpuinfo");
    h.bash_allowed("fogon", "cat /proc/self/status");
}

/// The run's MCP configuration holds the run's secret (a file named `fogon-run-mcp-*` in a
/// private directory, or inline on the command line of `claude`): neither the file nor the
/// command line of a process may be read.
#[test]
fn the_run_mcp_configuration_and_the_process_command_line_are_not_readable() {
    let h = Harness::new();
    for command in [
        "cat /var/fogon-private/fogon-run-mcp-run-1.json",
        "cat /var/fogon-private/fogon-run-mcp-*.json",
        "cat /var/fogon-private/*run-mcp*",
        "cat /proc/self/cmdline",
        "cat /proc/$PPID/cmdline",
        "tr '\\0' ' ' < /proc/1/cmdline",
        "cat /proc/*/cmdline",
        "cat /proc/self/cmd*",
    ] {
        h.blocked(
            "fogon",
            "Bash",
            &json!({ "command": command }),
            "reading credentials",
        );
    }
    h.blocked(
        "fogon",
        "Read",
        &path("/var/fogon-private/fogon-run-mcp-run-1.json"),
        "reading credentials",
    );
    h.blocked(
        "fogon",
        "Read",
        &path("/proc/1234/cmdline"),
        "reading credentials",
    );
}

/// The guard policy of a run is as protected as its secret: the agent cannot read or rewrite it.
#[test]
fn the_run_policy_file_is_not_readable() {
    let h = Harness::new();
    h.blocked(
        "fogon",
        "Bash",
        &json!({ "command": "cat /tmp/fogon-run-files/fogon-run-policy-run-1.json" }),
        "reading credentials",
    );
}
