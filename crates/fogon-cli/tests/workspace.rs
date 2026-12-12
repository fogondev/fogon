//! `fogon workspace create|ls` and `--workspace` on `fogon orchestrator token` (D140, T1.4):
//! against a real server on an ephemeral loopback port, through the binary.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)] // test code may panic

mod support;

use support::{Machine, Server, text};

fn token_id(stderr: &str) -> String {
    stderr
        .split_whitespace()
        .skip_while(|word| *word != "token")
        .nth(1)
        .unwrap()
        .to_owned()
}

/// Mints a user token with `extra` options, authenticated by `with` on stdin; returns the secret.
fn mint(machine: &Machine, url: &str, with: &str, extra: &[&str]) -> String {
    let mut args = vec![
        "orchestrator",
        "token",
        "create",
        "--orchestrator",
        url,
        "--kind",
        "user",
        "--token-stdin",
    ];
    args.extend_from_slice(extra);
    let out = machine.run(&args, &format!("{with}\n"));
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    text(&out.stdout).trim().to_owned()
}

fn names(out: &str) -> Vec<&str> {
    out.lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

#[test]
fn the_operator_creates_a_workspace_and_lists_it() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);

    let created = machine.run(
        &[
            "workspace",
            "create",
            "acme",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    assert!(text(&created.stderr).contains("created workspace acme"));
    assert!(!text(&created.stderr).contains(&server.admin));

    // The keychain works too, like the token commands.
    machine.keychain_put(&server.url, &server.admin);
    let listed = machine.run(&["workspace", "ls", "--orchestrator", &server.url], "");
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    let found = names(&text(&listed.stdout)).join(",");
    assert!(
        found.contains("acme") && found.contains("default"),
        "{found}"
    );
}

#[test]
fn an_admin_cannot_create_a_workspace_and_is_told_so() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let admin = mint(&machine, &server.url, &server.admin, &["--admin"]);

    let refused = machine.run(
        &[
            "workspace",
            "create",
            "acme",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{admin}\n"),
    );
    assert_eq!(refused.status.code(), Some(1));
    let said = text(&refused.stderr);
    assert!(said.contains("operator"), "a clear message: {said}");
    assert!(!said.contains(&admin));

    // An admin still lists what it sees: its own workspace.
    let listed = machine.run(
        &[
            "workspace",
            "ls",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{admin}\n"),
    );
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    assert_eq!(names(&text(&listed.stdout)), ["default"]);
}

#[test]
fn a_bad_workspace_name_is_refused() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let out = machine.run(
        &[
            "workspace",
            "create",
            "Not Valid",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
}

#[test]
fn workspace_option_mints_a_token_of_that_workspace_and_without_it_nothing_changes() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let created = machine.run(
        &[
            "workspace",
            "create",
            "acme",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    assert_eq!(created.status.code(), Some(0));

    // With --workspace: an acme admin that sees only acme.
    let acme = mint(
        &machine,
        &server.url,
        &server.admin,
        &["--workspace", "acme", "--admin"],
    );
    let listed = machine.run(
        &[
            "workspace",
            "ls",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{acme}\n"),
    );
    assert_eq!(
        names(&text(&listed.stdout)),
        ["acme"],
        "{}",
        text(&listed.stderr)
    );

    // The acme admin works inside acme (registration token, revoke) with --workspace acme.
    let revoke_me = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "user",
            "--workspace",
            "acme",
            "--token-stdin",
        ],
        &format!("{acme}\n"),
    );
    assert_eq!(
        revoke_me.status.code(),
        Some(0),
        "{}",
        text(&revoke_me.stderr)
    );
    let id = token_id(&text(&revoke_me.stderr));
    let revoked = machine.run(
        &[
            "orchestrator",
            "token",
            "revoke",
            &id,
            "--orchestrator",
            &server.url,
            "--workspace",
            "acme",
            "--token-stdin",
        ],
        &format!("{acme}\n"),
    );
    assert_eq!(revoked.status.code(), Some(0), "{}", text(&revoked.stderr));

    // Naming another workspace with acme's token is refused.
    let wrong = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "user",
            "--workspace",
            "default",
            "--token-stdin",
        ],
        &format!("{acme}\n"),
    );
    assert_eq!(wrong.status.code(), Some(1), "{}", text(&wrong.stderr));

    // Without --workspace the token lands where it always did: the caller's workspace.
    let plain = mint(&machine, &server.url, &server.admin, &[]);
    let seen = machine.run(
        &[
            "workspace",
            "ls",
            "--orchestrator",
            &server.url,
            "--token-stdin",
        ],
        &format!("{plain}\n"),
    );
    assert_eq!(
        names(&text(&seen.stdout)),
        ["default"],
        "{}",
        text(&seen.stderr)
    );
    let reg = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "registration",
            "--workspace",
            "acme",
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    assert_eq!(reg.status.code(), Some(0), "{}", text(&reg.stderr));
}

#[test]
fn an_invalid_workspace_option_is_a_usage_error() {
    let machine = Machine::new();
    let out = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            "http://127.0.0.1:9",
            "--kind",
            "user",
            "--workspace",
            "Bad Name",
            "--token-stdin",
        ],
        "x\n",
    );
    assert_eq!(out.status.code(), Some(2), "{}", text(&out.stderr));
}
