//! `fogon audit` (S3, D140): who did what in a workspace, through the binary against a real server
//! on an ephemeral loopback port.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)] // test code may panic

mod support;

use support::{Machine, Server, text};

fn run(machine: &Machine, url: &str, token: &str, args: &[&str]) -> std::process::Output {
    let mut all = args.to_vec();
    all.extend_from_slice(&["--orchestrator", url, "--token-stdin"]);
    machine.run(&all, &format!("{token}\n"))
}

#[test]
fn the_audit_lists_what_was_done_newest_first_and_who_did_it() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);

    let made = run(
        &machine,
        &server.url,
        &server.admin,
        &["agent", "create", "reviewer"],
    );
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let removed = run(
        &machine,
        &server.url,
        &server.admin,
        &["agent", "rm", "reviewer"],
    );
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    // A member's attempt is refused, and recorded as such.
    let minted = run(
        &machine,
        &server.url,
        &server.admin,
        &[
            "orchestrator",
            "token",
            "create",
            "--kind",
            "user",
            "--label",
            "bob",
        ],
    );
    assert_eq!(minted.status.code(), Some(0), "{}", text(&minted.stderr));
    let member = text(&minted.stdout).trim().to_owned();
    let refused = run(
        &machine,
        &server.url,
        &member,
        &["agent", "create", "sneaky"],
    );
    assert_eq!(refused.status.code(), Some(1));

    let listed = run(&machine, &server.url, &server.admin, &["audit"]);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let out = text(&listed.stdout);
    let rows: Vec<Vec<&str>> = out.lines().map(|l| l.split('\t').collect()).collect();
    // Newest first: the refusal, the token, the removal, the creation.
    let shape: Vec<(&str, &str, &str)> = rows.iter().map(|r| (r[1], r[2], r[4])).collect();
    assert_eq!(rows.len(), 4, "{out}");
    assert_eq!(shape[0], ("bob", "agent.create", "refused 403"), "{out}");
    assert_eq!(shape[2].1, "agent.delete", "{out}");
    assert_eq!(shape[3].1, "agent.create", "{out}");
    assert_eq!(rows[3][3], "reviewer");
    assert_eq!(shape[3].2, "ok");
    // The time is a readable UTC stamp.
    assert!(
        rows[3][0].ends_with('Z') && rows[3][0].contains('T'),
        "{out}"
    );

    let one = run(
        &machine,
        &server.url,
        &server.admin,
        &["audit", "--limit", "1", "--workspace", "default"],
    );
    assert_eq!(text(&one.stdout).lines().count(), 1);
}

#[test]
fn a_member_cannot_read_the_audit_and_a_bad_limit_is_a_usage_error() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let minted = run(
        &machine,
        &server.url,
        &server.admin,
        &["orchestrator", "token", "create", "--kind", "user"],
    );
    let member = text(&minted.stdout).trim().to_owned();
    let denied = run(&machine, &server.url, &member, &["audit"]);
    assert_eq!(denied.status.code(), Some(1));
    assert!(
        text(&denied.stderr).contains("refused"),
        "{}",
        text(&denied.stderr)
    );

    let bad = run(
        &machine,
        &server.url,
        &server.admin,
        &["audit", "--limit", "0"],
    );
    assert_eq!(bad.status.code(), Some(2));
}
