//! `fogon doctor` as a user runs it, against a simulated Multica.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

#[path = "../../fogon-multica/tests/support/mod.rs"]
mod support;

use std::process::Command;

use support::{Reply, Server, dead_url};

const TOKEN: &str = "mul_s3cr3t_t0k3n";

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// Runs `fogon <args>` with exactly the given Multica variables.
fn fogon(args: &[&str], env: &[(&str, &str)]) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .args(args)
        .env_remove("MULTICA_URL")
        .env_remove("MULTICA_API_TOKEN")
        .env_remove("MULTICA_WORKSPACE");
    for (name, value) in env {
        command.env(name, value);
    }
    let output = command.output().expect("the binary runs");
    let run = Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
    // AC10: the token is in neither stream, whatever happened.
    assert!(!run.stdout.contains(TOKEN), "stdout: {}", run.stdout);
    assert!(!run.stderr.contains(TOKEN), "stderr: {}", run.stderr);
    run
}

fn doctor(url: &str) -> Run {
    fogon(
        &["doctor"],
        &[
            ("MULTICA_URL", url),
            ("MULTICA_API_TOKEN", TOKEN),
            ("MULTICA_WORKSPACE", "fogondev"),
        ],
    )
}

#[test]
fn a_healthy_multica_prints_its_version_and_exits_zero() {
    let server = Server::healthy("fogondev", "{\"server_version\":\"v0.11.1\"}");
    let run = doctor(&server.url);
    assert_eq!(run.code, Some(0), "stderr: {}", run.stderr);
    assert_eq!(run.stdout, "ok   orchestrator connection: version 0.11.1\n");
    assert_eq!(run.stderr, "");
}

#[test]
fn rejected_credentials_fail_with_exit_one() {
    let server = Server::start(|_| Reply::status(401));
    let run = doctor(&server.url);
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.stdout,
        "FAIL orchestrator connection: the orchestrator rejected the credentials\n"
    );
}

#[test]
fn a_workspace_that_is_not_listed_fails_with_exit_one() {
    let server = Server::healthy("another", "{}");
    let run = doctor(&server.url);
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.stdout,
        "FAIL orchestrator connection: workspace 'fogondev' not found, or the account is not a member of it\n"
    );
}

#[test]
fn an_unreachable_multica_fails_with_exit_one() {
    let run = doctor(&dead_url());
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout
            .starts_with("FAIL orchestrator connection: orchestrator unreachable: "),
        "stdout: {}",
        run.stdout
    );
}

#[test]
fn an_unexpected_answer_fails_without_echoing_the_body() {
    let server = Server::start(|_| Reply::json(502, "secret-body-text"));
    let run = doctor(&server.url);
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.stdout,
        "FAIL orchestrator connection: unexpected response from the orchestrator: GET /api/workspaces returned HTTP 502\n"
    );
}

#[test]
fn missing_or_blank_variables_are_all_reported_and_nothing_is_requested() {
    let server = Server::healthy("fogondev", "{}");
    let cases: [(&[(&str, &str)], &str); 4] = [
        (&[], "MULTICA_URL, MULTICA_API_TOKEN, MULTICA_WORKSPACE"),
        (
            &[
                ("MULTICA_URL", server.url.as_str()),
                ("MULTICA_WORKSPACE", "  "),
            ],
            "MULTICA_API_TOKEN, MULTICA_WORKSPACE",
        ),
        (
            &[
                ("MULTICA_URL", server.url.as_str()),
                ("MULTICA_API_TOKEN", TOKEN),
                ("MULTICA_WORKSPACE", ""),
            ],
            "MULTICA_WORKSPACE",
        ),
        (
            &[
                ("MULTICA_API_TOKEN", TOKEN),
                ("MULTICA_WORKSPACE", "fogondev"),
            ],
            "MULTICA_URL",
        ),
    ];
    for (env, missing) in cases {
        let run = fogon(&["doctor"], env);
        assert_eq!(run.code, Some(1), "{missing}");
        assert_eq!(run.stdout, "");
        assert_eq!(
            run.stderr,
            format!("error: missing environment variables: {missing}\n")
        );
    }
    assert!(server.requests().is_empty());
}

#[test]
fn an_invalid_url_is_named_but_never_echoed_and_nothing_is_requested() {
    for url in [
        "not a url",
        "ftp://example.com",
        "http://example.com",
        "http://localhost.evil.example",
        "https://user:hunter2@example.com",
        "https://example.com?x=1",
        "https://example.com/#frag",
    ] {
        let run = fogon(
            &["doctor"],
            &[
                ("MULTICA_URL", url),
                ("MULTICA_API_TOKEN", TOKEN),
                ("MULTICA_WORKSPACE", "fogondev"),
            ],
        );
        assert_eq!(run.code, Some(1), "{url}");
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr.starts_with("error: MULTICA_URL is invalid: "),
            "{}",
            run.stderr
        );
        assert!(!run.stderr.contains("hunter2"), "{}", run.stderr);
        assert!(!run.stderr.contains("example.com"), "{}", run.stderr);
    }
}

#[test]
fn a_token_or_workspace_that_is_not_a_header_value_is_named_but_not_echoed() {
    let server = Server::healthy("fogondev", "{}");
    for (token, workspace, name) in [
        ("tok\r\nen", "fogondev", "MULTICA_API_TOKEN"),
        (TOKEN, "fogon\r\ndev", "MULTICA_WORKSPACE"),
    ] {
        let run = fogon(
            &["doctor"],
            &[
                ("MULTICA_URL", &server.url),
                ("MULTICA_API_TOKEN", token),
                ("MULTICA_WORKSPACE", workspace),
            ],
        );
        assert_eq!(run.code, Some(1));
        assert!(
            run.stderr.starts_with(&format!("error: {name} is invalid")),
            "{}",
            run.stderr
        );
        assert!(!run.stderr.contains("tok\r"), "{}", run.stderr);
    }
    assert!(server.requests().is_empty());
}

#[test]
fn an_environment_proxy_never_sees_a_loopback_http_request() {
    let proxy = Server::start(|_| Reply::status(500));
    let server = Server::healthy("fogondev", "{\"server_version\":\"1.0.0\"}");
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .arg("doctor")
        .env("MULTICA_URL", &server.url)
        .env("MULTICA_API_TOKEN", TOKEN)
        .env("MULTICA_WORKSPACE", "fogondev")
        .env("HTTP_PROXY", &proxy.url)
        .env("http_proxy", &proxy.url)
        .env("ALL_PROXY", &proxy.url)
        .output()
        .expect("the binary runs");
    assert_eq!(output.status.code(), Some(0));
    assert!(proxy.requests().is_empty(), "the proxy saw the request");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn the_help_lists_and_describes_doctor() {
    let run = fogon(&["--help"], &[]);
    assert_eq!(run.code, Some(0));
    assert!(run.stdout.contains("doctor"), "{}", run.stdout);

    let run = fogon(&["doctor", "--help"], &[]);
    assert_eq!(run.code, Some(0));
    assert!(run.stdout.contains("Multica"), "{}", run.stdout);
    assert!(run.stdout.contains("MULTICA_API_TOKEN"), "{}", run.stdout);
}
