//! `fogon runtime register|status|serve`: the token goes to the keychain and nowhere else, a URL
//! that is not https (loopback aside) is refused with its reason, and a registration is not
//! spent on a keychain that cannot keep the answer.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::assertions_on_result_states
)] // test code may panic

mod support;

use support::{Machine, Server, text};

fn registration_token(machine: &Machine, server: &Server) -> String {
    let out = machine.run(
        &[
            "orchestrator",
            "token",
            "create",
            "--orchestrator",
            &server.url,
            "--kind",
            "registration",
            "--token-stdin",
        ],
        &format!("{}\n", server.admin),
    );
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    text(&out.stdout).trim().to_owned()
}

fn register(machine: &Machine, url: &str, name: &str, token: &str) -> std::process::Output {
    machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            url,
            "--name",
            name,
            "--launcher",
            "host",
            "--label",
            "lab",
            "--token-stdin",
        ],
        &format!("{token}\n"),
    )
}

#[test]
fn registering_keeps_the_runtime_token_in_the_keychain_and_prints_it_nowhere() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);

    let out = register(&machine, &server.url, "mac", &token);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let said = format!("{}{}", text(&out.stdout), text(&out.stderr));
    let kept = machine.keychain_entries();
    assert_eq!(kept.len(), 1, "one entry in the keychain");
    let runtime_token = &kept[0];
    assert!(runtime_token.len() >= 32);
    assert_ne!(runtime_token, &token, "the registration token was traded");
    assert!(!said.contains(runtime_token.as_str()), "{said}");
    assert!(!said.contains(&token), "{said}");

    // Nothing on disk carries a secret.
    let file = std::fs::read_to_string(machine.home.path().join(".fogon/runtime.json")).unwrap();
    assert!(
        !file.contains(runtime_token.as_str()) && !file.contains(&token),
        "{file}"
    );
    assert!(
        file.contains("\"mac\"") && file.contains(&server.url),
        "{file}"
    );

    let status = machine.run(&["runtime", "status"], "");
    assert_eq!(status.status.code(), Some(0), "{}", text(&status.stderr));
    let shown = text(&status.stdout);
    assert!(
        shown.contains("runtime: mac") && shown.contains("stored in the keychain"),
        "{shown}"
    );
    assert!(shown.contains("orchestrator answers: yes"), "{shown}");
    assert!(!shown.contains(runtime_token.as_str()));

    // The registration token worked once.
    let twice = register(&machine, &server.url, "mac-2", &token);
    assert_eq!(twice.status.code(), Some(1));
}

#[test]
fn a_keychain_that_cannot_keep_the_token_does_not_spend_the_registration() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);

    let mut broken = machine.command();
    broken
        .args([
            "runtime",
            "register",
            "--orchestrator",
            &server.url,
            "--name",
            "mac",
            "--launcher",
            "host",
            "--token-stdin",
        ])
        .env("FOGON_TEST_CREDENTIAL_STORE_FAIL", "unavailable")
        .stdin(std::process::Stdio::piped());
    let mut child = broken.spawn().unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        format!("{token}\n").as_bytes(),
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("nothing was registered"),
        "{}",
        text(&out.stderr)
    );
    assert!(!text(&out.stderr).contains(&token));

    let fine = register(&machine, &server.url, "mac", &token);
    assert_eq!(
        fine.status.code(),
        Some(0),
        "the registration token is still good"
    );
}

#[test]
fn an_orchestrator_url_that_is_not_https_is_refused_with_the_reason_and_before_asking() {
    let machine = Machine::new();
    let out = register(&machine, "http://orchestrator.example.com", "mac", "tok");
    assert_eq!(out.status.code(), Some(2));
    let said = text(&out.stderr);
    assert!(
        said.contains("https") && said.contains("localhost"),
        "{said}"
    );
    assert!(
        !said.contains("orchestrator.example.com"),
        "the URL is never echoed: {said}"
    );
    assert_eq!(machine.keychain_entries().len(), 0);
}

#[test]
fn the_registration_token_is_never_an_argument() {
    let machine = Machine::new();
    let out = machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            "http://127.0.0.1:9",
            "--name",
            "mac",
        ],
        "tok\n",
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(text(&out.stderr).contains("--token-stdin"));
    let bad = machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            "http://127.0.0.1:9",
            "--name",
            "mac",
            "--launcher",
            "podman",
            "--token-stdin",
        ],
        "tok\n",
    );
    assert_eq!(
        bad.status.code(),
        Some(2),
        "only sbx, docker and host exist"
    );
}

#[test]
fn a_machine_that_never_registered_says_so() {
    let machine = Machine::new();
    for args in [vec!["runtime", "status"], vec!["runtime", "serve"]] {
        let out = machine.run(&args, "");
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(
            text(&out.stderr).contains("not registered"),
            "{}",
            text(&out.stderr)
        );
    }
}
