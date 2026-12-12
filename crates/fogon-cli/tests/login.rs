//! `fogon login` and `fogon logout`: the token of a remote orchestrator goes to the keychain after
//! the orchestrator accepts it; a local orchestrator needs no login. Real binary, real
//! orchestrator process, dummy keychain.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod support;

use std::fs;

use support::{Machine, Server, text};

fn write_factory(machine: &Machine, orchestrator: &str) {
    let dir = machine.home.path().join(".fogon");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("factory.yaml"),
        format!(
            "orchestrator:\n  {orchestrator}\nproviders: [claude-code]\nagent_profiles:\n  - name: default\n    provider: claude-code\n"
        ),
    )
    .unwrap();
}

#[test]
fn a_local_orchestrator_needs_no_login_and_stores_nothing() {
    let machine = Machine::new();
    write_factory(&machine, "mode: local");
    let run = machine.run(&["login", "--token-stdin"], "tok\n");
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    assert!(text(&run.stdout).contains("no login is needed"));
    assert_eq!(machine.keychain_entries(), Vec::<String>::new());
}

#[test]
fn the_token_is_checked_with_the_orchestrator_and_then_stored() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let run = machine.run(
        &["login", "--url", &server.url, "--token-stdin"],
        &format!("{}\n", server.admin),
    );
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    let shown = text(&run.stdout);
    assert!(shown.contains("accepted the token"), "{shown}");
    assert!(shown.contains("Token stored in"), "{shown}");
    assert!(!shown.contains(&server.admin));
    assert!(!text(&run.stderr).contains(&server.admin));
    assert_eq!(
        machine.keychain_entries(),
        std::slice::from_ref(&server.admin)
    );
}

#[test]
fn the_url_comes_from_the_file_when_the_orchestrator_is_remote() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    write_factory(&machine, &format!("mode: remote\n  url: {}", server.url));
    let run = machine.run(&["login", "--token-stdin"], &format!("{}\n", server.admin));
    assert_eq!(run.status.code(), Some(0), "{}", text(&run.stderr));
    assert!(
        text(&run.stdout).contains("(from "),
        "{}",
        text(&run.stdout)
    );
    assert_eq!(machine.keychain_entries().len(), 1);
}

#[test]
fn a_token_the_orchestrator_refuses_is_not_stored() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let run = machine.run(
        &["login", "--url", &server.url, "--token-stdin"],
        "wrong-token-value\n",
    );
    assert_eq!(run.status.code(), Some(1));
    assert_eq!(machine.keychain_entries(), Vec::<String>::new());
    assert!(!text(&run.stdout).contains("wrong-token-value"));
    assert!(!text(&run.stderr).contains("wrong-token-value"));
}

#[test]
fn without_a_url_or_a_file_it_is_a_usage_error() {
    let machine = Machine::new();
    let run = machine.run(&["login", "--token-stdin"], "tok\n");
    assert_eq!(run.status.code(), Some(2));
    assert!(text(&run.stderr).contains("--url is required"));
}

#[test]
fn a_plain_http_url_to_another_host_is_refused_before_any_token_is_read() {
    let machine = Machine::new();
    let run = machine.run(
        &[
            "login",
            "--url",
            "http://orchestrator.example.com",
            "--token-stdin",
        ],
        "tok\n",
    );
    assert_eq!(run.status.code(), Some(2));
    assert!(text(&run.stderr).contains("the URL is invalid"));
    assert_eq!(machine.keychain_entries(), Vec::<String>::new());
}

#[test]
fn a_token_is_never_an_argument() {
    let machine = Machine::new();
    let run = machine.run(
        &["login", "--url", "http://127.0.0.1:1", "--token", "x"],
        "",
    );
    assert_eq!(run.status.code(), Some(2));
}

#[test]
fn an_empty_token_is_a_usage_error() {
    let machine = Machine::new();
    let run = machine.run(
        &["login", "--url", "http://127.0.0.1:1", "--token-stdin"],
        "\n",
    );
    assert_eq!(run.status.code(), Some(2));
    assert!(text(&run.stderr).contains("the token is empty"));
}

#[test]
fn logout_removes_the_entry_and_says_so_when_there_is_none() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    machine.run(
        &["login", "--url", &server.url, "--token-stdin"],
        &format!("{}\n", server.admin),
    );
    let first = machine.run(&["logout", "--url", &server.url], "");
    assert_eq!(first.status.code(), Some(0));
    assert!(text(&first.stdout).contains("Removed the orchestrator token"));
    assert_eq!(machine.keychain_entries(), Vec::<String>::new());
    let second = machine.run(&["logout", "--url", &server.url], "");
    assert_eq!(second.status.code(), Some(0));
    assert!(text(&second.stdout).contains("No orchestrator token stored"));
}
