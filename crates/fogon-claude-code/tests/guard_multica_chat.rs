//! FOGO-111: no agent may run the agent-side `multica chat` commands.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod common;

use common::{Harness, STATIONS};

const NOT_ALLOWED: &str = "multica subcommand not allowed for this agent: ";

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

#[test]
fn chat_paths_are_refused_for_every_agent() {
    let h = Harness::new();
    for path in PATHS {
        for station in STATIONS {
            h.bash_blocked(
                station,
                &format!("multica {path} X"),
                &format!("{NOT_ALLOWED}{path}"),
            );
            h.bash_blocked(
                station,
                &format!("\"$MULTICA_CLI_PATH\" {path} X"),
                &format!("{NOT_ALLOWED}{path}"),
            );
        }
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
        h.bash_blocked("fogon", command, &format!("{NOT_ALLOWED}{path}"));
    }
}

#[test]
fn bypass_forms_are_refused() {
    let h = Harness::new();
    for command in [
        "multica \"chat history\"",
        "true && multica chat history",
        "echo x | multica chat history",
        "A=1 multica chat history",
        "env multica chat history",
    ] {
        h.bash_blocked("fogon", command, "");
    }
}
