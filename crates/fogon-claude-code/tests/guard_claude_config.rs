//! A role never writes Claude Code's project settings (CISO J1 on FOGO-116): hooks, MCP servers,
//! the status line and credential helpers in `.claude/` or `.mcp.json` run outside the OS sandbox
//! in the next session, so a planted one would escape it.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::Harness;
use serde_json::json;

const ROLES: [&str; 6] = [
    "developer",
    "devops",
    "ciso",
    "architect",
    "qa",
    "chief-of-staff",
];

#[test]
fn no_role_writes_claude_code_settings_in_its_workdir() {
    let h = Harness::new();
    for role in ROLES {
        for path in [
            h.workdir.join(".claude/settings.local.json"),
            h.workdir.join("repo/.claude/settings.json"),
            h.workdir.join("repo/.Claude/hooks/start.sh"),
            h.workdir.join(".mcp.json"),
            h.workdir.join("repo/.mcp.json"),
        ] {
            for (tool, input) in [
                ("Write", json!({"file_path": path, "content": "{}"})),
                (
                    "Edit",
                    json!({"file_path": path, "old_string": "a", "new_string": "b"}),
                ),
            ] {
                h.blocked(role, tool, &input, "writing Claude Code settings");
            }
        }
    }
    h.bash_blocked(
        "developer",
        "echo x > repo/.claude/settings.json",
        "writing Claude Code settings",
    );
}

#[test]
fn files_that_only_look_alike_are_still_written() {
    let h = Harness::new();
    for path in [
        "docs/claude.md",
        "repo/notes.mcp.json.md",
        "repo/.claudeignore",
    ] {
        h.allowed(
            "developer",
            "Write",
            &json!({"file_path": h.workdir.join(path), "content": "x"}),
        );
    }
}
