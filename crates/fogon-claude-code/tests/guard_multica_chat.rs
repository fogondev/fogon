//! FOGO-111: only the Chief of Staff may run the agent-side `multica chat` commands.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, ROLES};

const NOT_ALLOWED: &str = "multica subcommand not allowed for this role: ";
const OVERRIDE: &str = "multica: overriding the server, profile or workspace is not allowed";
const EXTERNAL: &str = "multica: files outside the working directory are not allowed";
const INSTRUCTION_FILE: &str = "multica: --instruction-file is not allowed; pass --instruction";

const PATHS: [&str; 9] = [
    "chat history",
    "chat thread",
    "chat wakeup create",
    "chat wakeup list",
    "chat wakeup get",
    "chat wakeup cancel",
    "chat wakeup checkin",
    "chat wakeup finish",
    "chat wakeup update",
];

const COS: &str = "chief-of-staff";

#[test]
fn each_path_is_allowed_for_the_chief_of_staff_only() {
    let h = Harness::new();
    for path in PATHS {
        h.bash_allowed(COS, &format!("multica {path} X"));
        h.bash_allowed(COS, &format!("\"$MULTICA_CLI_PATH\" {path} X"));
        for role in ROLES.iter().filter(|r| r.id() != COS) {
            h.bash_blocked(
                role.id(),
                &format!("multica {path} X"),
                &format!("{NOT_ALLOWED}{path}"),
            );
        }
    }
}

#[test]
fn overrides_and_external_files_are_refused_on_chat_paths() {
    let h = Harness::new();
    let flags = [
        "--server-url http://x",
        "--server-url=http://x",
        "--profile dev",
        "--profile=dev",
        "--workspace-id w",
        "--workspace-id=w",
    ];
    for path in PATHS {
        for flag in flags {
            h.bash_blocked(COS, &format!("multica {path} X {flag}"), OVERRIDE);
            h.bash_blocked(COS, &format!("multica {flag} {path} X"), OVERRIDE);
        }
        for flag in ["--allow-external-file", "--allow-external-file=true"] {
            h.bash_blocked(COS, &format!("multica {path} X {flag}"), EXTERNAL);
        }
    }
}

#[test]
fn instruction_file_is_refused_on_chat_wakeups() {
    let h = Harness::new();
    for path in PATHS.iter().filter(|p| p.starts_with("chat wakeup")) {
        h.bash_blocked(
            COS,
            &format!("multica {path} X --instruction-file v"),
            INSTRUCTION_FILE,
        );
        h.bash_blocked(
            COS,
            &format!("multica {path} X --instruction-file=v"),
            INSTRUCTION_FILE,
        );
        h.bash_allowed(COS, &format!("multica {path} X --instruction \"x\""));
    }
}

#[test]
fn other_chat_words_are_refused() {
    let h = Harness::new();
    for (command, path) in [
        ("multica chat", "chat"),
        ("multica chat wakeup", "chat wakeup"),
        ("multica chat --debug history", "chat"),
        ("multica chat session list", "chat session list"),
        ("multica chat send x", "chat send x"),
    ] {
        h.bash_blocked(COS, command, &format!("{NOT_ALLOWED}{path}"));
    }
}

#[test]
fn bypass_forms_are_refused_for_other_roles() {
    let h = Harness::new();
    for command in [
        "multica \"chat history\"",
        "true && multica chat history",
        "echo x | multica chat history",
        "A=1 multica chat history",
        "env multica chat history",
    ] {
        h.bash_blocked("developer", command, "");
    }
}
