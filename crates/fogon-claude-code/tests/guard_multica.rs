//! FOGO-79: the guard allows only the `multica` subcommands of each role.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};
use fogon_core::factory::application::BrigadePack;
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::json;

const NOT_ALLOWED: &str = "multica subcommand not allowed for this role: ";
const OVERRIDE: &str = "multica: overriding the server, profile or workspace is not allowed";
const EXTERNAL: &str = "multica: files outside the working directory are not allowed";

fn listed(role: fogon_core::factory::domain::Role) -> Vec<String> {
    EmbeddedBrigadePack
        .role(role)
        .unwrap()
        .permissions
        .multica
        .names()
        .to_vec()
}

#[test]
fn every_listed_path_is_allowed_for_its_role() {
    let h = Harness::new();
    for role in ROLES {
        for path in listed(role) {
            // `attachment download` needs its confined destination (FOGO-74).
            let tail = if path == "attachment download" {
                "X --output-dir .fogon/tmp/qa-import"
            } else {
                "X"
            };
            h.bash_allowed(role.id(), &format!("multica {path} {tail}"));
            h.bash_allowed(role.id(), &format!("\"$MULTICA_CLI_PATH\" {path} {tail}"));
        }
    }
}

#[test]
fn the_real_headers_match_the_spec() {
    let common = [
        "version",
        "issue get",
        "issue list",
        "issue children",
        "issue runs",
        "issue pull-requests",
        "issue comment list",
        "issue comment add",
        "issue metadata get",
        "issue metadata list",
        "issue metadata set",
        "issue status",
        "issue assign",
    ];
    for role in ROLES {
        let mut expected: Vec<&str> = common.to_vec();
        if matches!(role.id(), "ciso" | "developer") {
            expected.insert(1, "attachment download");
        }
        match role.id() {
            "chief-of-staff" => expected.extend([
                "issue create",
                "issue update",
                "issue wakeup create",
                "issue wakeup list",
                "issue wakeup get",
                "issue wakeup disable",
                "issue wakeup checkin",
                "chat history",
                "chat thread",
                "chat wakeup create",
                "chat wakeup list",
                "chat wakeup get",
                "chat wakeup cancel",
                "chat wakeup checkin",
                "chat wakeup finish",
                "chat wakeup update",
            ]),
            "architect" => expected.extend(["issue create", "issue update"]),
            // FOGO-173 (N9): the Developer reads the status history the guard rule relies on.
            "developer" => expected.push("issue timeline"),
            _ => {}
        }
        assert_eq!(listed(role), expected, "{}", role.id());
    }
}

#[test]
fn repo_checkout_is_refused_for_every_role() {
    // D70: its worktrees keep their git data where the daemon runs git outside the sandbox.
    let h = Harness::new();
    for role in ROLES {
        h.bash_blocked(
            role.id(),
            "multica repo checkout https://github.com/fogondev/fogon",
            &format!("{NOT_ALLOWED}repo checkout"),
        );
    }
}

#[test]
fn other_subcommands_are_refused_for_every_role() {
    let h = Harness::new();
    let cases = [
        (
            "multica agent update ID --mcp-config-file /tmp/x.json",
            "agent update",
        ),
        ("multica agent get ID", "agent get"),
        ("multica agent list", "agent list"),
        ("multica daemon stop", "daemon stop"),
        ("multica daemon status", "daemon status"),
        ("multica workspace list", "workspace list"),
        ("multica runtime list", "runtime list"),
        ("multica skill list", "skill list"),
        ("multica autopilot list", "autopilot list"),
        ("multica config set x y", "config set x"),
        ("multica login", "login"),
        ("multica auth status", "auth status"),
        ("multica issue delete X", "issue delete X"),
        ("multica issue comment delete X", "issue comment delete"),
        (
            "multica issue metadata delete X --key k",
            "issue metadata delete",
        ),
        ("multica", "(none)"),
        ("multica --debug issue get X", "(none)"),
        ("multica issue", "issue"),
        ("multica \"issue get\" X", "issue get"),
    ];
    for role in ROLES {
        for (command, path) in cases {
            h.bash_blocked(role.id(), command, &format!("{NOT_ALLOWED}{path}"));
        }
    }
}

/// B2: `issue pull-requests` has `link` and `unlink`; only the read form is granted.
#[test]
fn pull_request_links_cannot_be_written() {
    let h = Harness::new();
    for role in ROLES {
        h.bash_allowed(role.id(), "multica issue pull-requests X");
        for word in ["link", "unlink"] {
            for command in [
                format!("multica issue pull-requests X {word} https://github.com/o/r/pull/1"),
                format!("multica issue pull-requests {word} X"),
            ] {
                h.bash_blocked(
                    role.id(),
                    &command,
                    &format!("{NOT_ALLOWED}issue pull-requests {word}"),
                );
            }
        }
    }
}

#[test]
fn the_exact_message_is_the_policy_line() {
    let h = Harness::new();
    let verdict = h.run(
        "developer",
        "Bash",
        &json!({"command": "multica agent update ID --mcp-config-file /tmp/x.json"}),
    );
    assert_eq!(
        verdict.message().as_deref(),
        Some(
            "fogon policy (developer): multica subcommand not allowed for this role: agent update ID"
        )
    );
}

#[test]
fn creating_and_updating_issues_depends_on_the_role() {
    let h = Harness::new();
    for role in ["chief-of-staff", "architect"] {
        h.bash_allowed(role, "multica issue create --title t");
        h.bash_allowed(role, "multica issue update X --title t");
    }
    for role in ["developer", "devops", "ciso"] {
        h.bash_blocked(role, "multica issue create --title t", "issue create");
        h.bash_blocked(role, "multica issue update X --title t", "issue update");
    }
    h.bash_allowed("chief-of-staff", "multica issue wakeup create X --in 5m");
    for role in ["architect", "developer", "devops", "ciso"] {
        h.bash_blocked(role, "multica issue wakeup create X", "issue wakeup create");
    }
}

#[test]
fn override_flags_are_refused_before_or_after_the_path() {
    let h = Harness::new();
    let flags = [
        "--server-url http://x",
        "--server-url=http://x",
        "--profile dev",
        "--profile=dev",
        "--workspace-id w",
        "--workspace-id=w",
    ];
    for role in ROLES {
        for flag in flags {
            h.bash_blocked(role.id(), &format!("multica issue get X {flag}"), OVERRIDE);
            h.bash_blocked(role.id(), &format!("multica {flag} issue get X"), OVERRIDE);
        }
        for flag in ["--allow-external-file", "--allow-external-file=true"] {
            h.bash_blocked(
                role.id(),
                &format!("multica issue comment add X --attachment /etc/hosts {flag}"),
                EXTERNAL,
            );
        }
    }
}

#[test]
fn bypass_forms_are_refused() {
    let h = Harness::new();
    let cases = [
        ("\"multica\" agent update x", NOT_ALLOWED),
        ("'multica' 'agent' 'update' x", NOT_ALLOWED),
        ("mul\"\"tica agent update x", NOT_ALLOWED),
        ("multica issue get X && multica agent update x", NOT_ALLOWED),
        ("multica issue get X; multica agent update x", NOT_ALLOWED),
        ("multica issue get X || multica daemon stop", NOT_ALLOWED),
        ("echo x | multica agent update x", NOT_ALLOWED),
        ("env multica agent update x", "reading the environment"),
        (
            "env MULTICA_SERVER_URL=x multica issue get X",
            "reading the environment",
        ),
        (
            "MULTICA_SERVER_URL=x multica issue get X",
            "changing how commands are found",
        ),
        (
            "MULTICA_PROFILE=dev multica issue get X",
            "changing how commands are found",
        ),
        (
            "MULTICA_WORKSPACE_ID=w multica issue get X",
            "changing how commands are found",
        ),
        ("export MULTICA_SERVER_URL=x", "reading the environment"),
        (
            "/usr/local/bin/multica agent update x",
            "command path not allowed",
        ),
        (
            "\"${MULTICA_CLI_PATH}\" agent update x",
            "changing MULTICA_CLI_PATH",
        ),
        (
            "echo agent update x | xargs multica",
            "running another command",
        ),
        ("xargs multica issue get < ids", "running another command"),
        (
            "timeout 5 multica agent update x",
            "running another command",
        ),
        ("nohup multica agent update x", "running another command"),
        ("command multica agent update x", "running another command"),
        ("time multica agent update x", "running another command"),
        ("bash -c \"multica agent update x\"", "inline interpreter"),
        (
            "gh alias set m '!multica agent update x' --shell",
            "gh aliases and extensions run other commands",
        ),
        (
            "gh extension install x",
            "gh aliases and extensions run other commands",
        ),
        (
            "gh extension exec x",
            "gh aliases and extensions run other commands",
        ),
    ];
    for role in ROLES {
        for (command, reason) in cases {
            h.bash_blocked(role.id(), command, reason);
        }
    }
}

#[test]
fn a_policy_cannot_grant_what_the_catalog_does_not_list() {
    let h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    std::fs::write(
        &path,
        json!({
            "role": "developer", "write": ["**"], "deny_write": [], "commands": ["multica"],
            "multica": ["agent update", "issue get"], "network": false,
        })
        .to_string(),
    )
    .unwrap();
    let event = json!({"tool_name": "Bash", "tool_input": {"command": "multica agent update x"},
                       "cwd": h.workdir});
    let mut stdin = event.to_string().into_bytes();
    let verdict =
        fogon_claude_code::run_guard(Some(&path), &mut stdin.as_slice(), Some("/Users/fogon"));
    assert!(verdict.message().unwrap().contains(NOT_ALLOWED));
    stdin.clear();
}

#[test]
fn an_old_policy_without_the_key_loads_and_refuses_multica_only() {
    let h = Harness::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("policy.json");
    std::fs::write(
        &path,
        json!({
            "role": "developer", "write": ["**"], "deny_write": [], "commands": ["multica"],
            "network": false,
        })
        .to_string(),
    )
    .unwrap();
    let run = |tool: &str, input: serde_json::Value| {
        let event = json!({"tool_name": tool, "tool_input": input, "cwd": h.workdir});
        let bytes = event.to_string().into_bytes();
        fogon_claude_code::run_guard(Some(&path), &mut bytes.as_slice(), Some("/Users/fogon"))
    };
    let read = run("Read", json!({"file_path": h.workdir.join("a.txt")}));
    assert_eq!(read, fogon_claude_code::Verdict::Allow);
    let blocked = run("Bash", json!({"command": "multica issue get X"}));
    assert!(blocked.message().unwrap().contains(NOT_ALLOWED));
}
