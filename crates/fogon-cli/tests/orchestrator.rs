//! `fogon orchestrator serve` and `fogon orchestrator token ...` as a user runs them: a real
//! process on an ephemeral loopback port and the directory-backed test keychain.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

mod support;

use std::io::{BufRead, BufReader, Read};
use std::time::Duration;

use support::{Machine, Server, exit_code, text};

#[test]
fn serve_prints_the_admin_token_only_when_asked_and_only_on_stdout() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let mut with = Server::start(&machine, dir.path(), &[]);
    assert!(with.admin.len() >= 32, "an admin token: {:?}", with.admin);
    assert!(
        with.admin.starts_with("fgo_"),
        "the bootstrap issues an operator token (D140): {:?}",
        with.admin
    );
    with.signal("TERM");
    with.wait_for("stopped");
    assert_eq!(exit_code(&mut with.child, Duration::from_secs(10)), Some(0));

    let mut command = machine.command();
    command
        .args(["orchestrator", "serve", "--bind", "127.0.0.1:0", "--state"])
        .arg(dir.path().join("other.db"));
    let mut child = command.spawn().unwrap();
    let mut err = BufReader::new(child.stderr.take().unwrap());
    let mut line = String::new();
    while !line.contains("listening on") {
        line.clear();
        assert!(
            err.read_line(&mut line).unwrap() > 0,
            "it never said where it listens"
        );
    }
    assert!(line.contains("listening on http://127.0.0.1:"), "{line}");
    support::signal(child.id(), "INT");
    assert_eq!(exit_code(&mut child, Duration::from_secs(10)), Some(0));
    let mut out = String::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_string(&mut out)
        .unwrap();
    assert_eq!(out, "", "no --init-token, nothing on stdout");
}

#[test]
fn the_server_stops_cleanly_on_sigterm_and_on_sigint() {
    let machine = Machine::new();
    for name in ["TERM", "INT"] {
        let dir = tempfile::tempdir().unwrap();
        let mut server = Server::start(&machine, dir.path(), &[]);
        server.signal(name);
        assert_eq!(
            exit_code(&mut server.child, Duration::from_secs(10)),
            Some(0),
            "SIG{name}"
        );
    }
}

#[test]
fn a_bind_address_that_is_not_an_address_is_a_usage_error() {
    let machine = Machine::new();
    let out = machine.run(&["orchestrator", "serve", "--bind", "not-an-address"], "");
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn an_admin_creates_a_registration_token_and_a_user_token_and_revokes_one() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);

    let created = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "registration",
            "--expires",
            "1h",
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let registration = text(&created.stdout).trim().to_owned();
    assert!(
        registration.len() >= 32 && !registration.contains(' '),
        "{registration}"
    );
    let said = text(&created.stderr);
    assert!(
        !said.contains(&registration),
        "the token is only on stdout: {said}"
    );
    assert!(!said.contains(&server.admin));

    // The admin token can live in the keychain instead of stdin.
    machine.keychain_put(&server.url, &server.admin);
    let user = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "user",
            "--label",
            "laptop",
        ],
        "",
    );
    assert_eq!(user.status.code(), Some(0), "{}", text(&user.stderr));
    let id = text(&user.stderr)
        .split_whitespace()
        .skip_while(|word| *word != "token")
        .nth(1)
        .unwrap()
        .to_owned();

    let revoked = machine.run(
        &[
            "orchestrator",
            "token",
            "revoke",
            &id,
            "--orchestrator",
            &server.url,
        ],
        "",
    );
    assert_eq!(revoked.status.code(), Some(0), "{}", text(&revoked.stderr));
    let again = machine.run(
        &[
            "orchestrator",
            "token",
            "revoke",
            &id,
            "--orchestrator",
            &server.url,
        ],
        "",
    );
    assert_eq!(
        again.status.code(),
        Some(1),
        "a token revoked twice is refused"
    );
}

#[test]
fn a_token_that_is_not_an_admin_one_is_refused_and_never_echoed() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let wrong = "wrong-token-0123456789-wrong-token-0123456789";
    let out = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "user",
            "--token-stdin",
        ],
        wrong,
    );
    assert_eq!(out.status.code(), Some(1));
    let said = format!("{}{}", text(&out.stdout), text(&out.stderr));
    assert!(!said.contains(wrong), "{said}");
}

#[test]
fn what_cannot_be_asked_is_a_usage_error_before_any_request() {
    let machine = Machine::new();
    for (args, needle) in [
        (
            vec![
                "orchestrator",
                "token",
                "create",
                "--orchestrator",
                "http://127.0.0.1:9",
                "--kind",
                "user",
                "--expires",
                "1h",
                "--token-stdin",
            ],
            "--expires",
        ),
        (
            vec![
                "orchestrator",
                "token",
                "create",
                "--orchestrator",
                "http://127.0.0.1:9",
                "--kind",
                "registration",
                "--expires",
                "soon",
                "--token-stdin",
            ],
            "span",
        ),
        (
            vec![
                "orchestrator",
                "token",
                "create",
                "--orchestrator",
                "http://orchestrator.example.com",
                "--kind",
                "user",
                "--token-stdin",
            ],
            "https",
        ),
        (
            vec![
                "orchestrator",
                "token",
                "create",
                "--orchestrator",
                "http://127.0.0.1:9",
                "--kind",
                "robot",
            ],
            "robot",
        ),
    ] {
        let out = machine.run(&args, "tok\n");
        assert_eq!(
            out.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&out.stderr)
        );
        assert!(
            text(&out.stderr).contains(needle),
            "{args:?}: {}",
            text(&out.stderr)
        );
    }
}
