//! `fogon doctor` as a user runs it, against a simulated Multica and a `factory.yaml`. Every run uses
//! the directory-backed test keychain (`test-credential-store`), never the system's: the doctor reads
//! the eval token, and on a developer's Mac the real keychain would ask for their password.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

#[path = "../../fogon-multica/tests/support/mod.rs"]
mod support;

use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::json;
use support::{Reply, Server, dead_url};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
/// The last line of every run that gets to print a report.
const SKIPPED: &str = "host checks: skipped (run 'fogon doctor --host <runtime>' on the runtime's machine as the agents' user)";

/// The stderr of a run without the test keychain's warning line, which every command but
/// `--help` prints first.
fn without_keychain_warning(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|line| !line.starts_with("warning: using the test keychain"))
        .flat_map(|line| [line, "\n"])
        .collect()
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// A directory with a `factory.yaml` inside.
struct Workspace {
    dir: tempfile::TempDir,
}

impl Workspace {
    fn with_file(content: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("factory.yaml"), content).unwrap();
        Self { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("factory.yaml")
    }
}

/// A valid file whose orchestrator takes its three values from the environment.
const FILE: &str = "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  token: ${MULTICA_API_TOKEN}\n  workspace: ${MULTICA_WORKSPACE}\n";

fn file_with_url(url: &str) -> String {
    FILE.replace("${MULTICA_URL}", url)
}

/// Runs `fogon <args>` in `cwd` with exactly the given `MULTICA_*` variables.
fn fogon_in(cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> Run {
    let keychain = tempfile::tempdir().unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .current_dir(cwd)
        .args(args)
        .env("FOGON_TEST_CREDENTIAL_STORE", keychain.path())
        .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
        // No real Docker: the eval lines of the doctor must not depend on this machine.
        .env("FOGON_DOCKER", "/nonexistent/docker")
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
        stderr: without_keychain_warning(&output.stderr),
    };
    // AC9: the token is in neither stream, whatever happened.
    assert!(!run.stdout.contains(TOKEN), "stdout: {}", run.stdout);
    assert!(!run.stderr.contains(TOKEN), "stderr: {}", run.stderr);
    run
}

fn credentials(url: &str) -> [(&str, &str); 3] {
    [
        ("MULTICA_URL", url),
        ("MULTICA_API_TOKEN", TOKEN),
        ("MULTICA_WORKSPACE", "fogondev"),
    ]
}

/// Runs `fogon doctor --config <file>` with a standard environment.
fn doctor(workspace: &Workspace, url: &str) -> Run {
    let file = workspace.file();
    fogon_in(
        workspace.path(),
        &["doctor", "--config", file.to_str().unwrap()],
        &credentials(url),
    )
}

fn host_port(url: &str) -> &str {
    url.strip_prefix("http://").expect("a loopback http URL")
}

/// A healthy Multica for the `fogondev` workspace: the emulator, with the given server version.
fn healthy_multica(version: Option<&str>) -> Emulator {
    let mut seed = json!({
        "token": TOKEN,
        "workspace": {"id": "00000000-0000-4000-8000-000000000001", "slug": "fogondev"},
        "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}]
    });
    if let Some(version) = version {
        seed["server_version"] = json!(version);
    }
    let seed = Seed::from_json(&seed.to_string()).expect("the seed is valid");
    Emulator::start(seed).expect("the emulator starts")
}

#[test]
fn a_healthy_multica_prints_the_destination_then_its_version() {
    let multica = healthy_multica(Some("v0.11.1"));
    let workspace = Workspace::with_file(FILE);
    let run = doctor(&workspace, multica.url());
    assert_eq!(run.code, Some(0), "stderr: {}", run.stderr);
    let report = format!(
        "orchestrator: {} (from {})\ncredentials: token from environment variable MULTICA_API_TOKEN\nok   orchestrator connection: version 0.11.1\n{SKIPPED}\n",
        host_port(multica.url()),
        workspace.file().display()
    );
    let eval = run.stdout.strip_prefix(&report).expect("the report first");
    // The three eval lines (FOGO-59 E14) follow, as warnings: with no `docker`, the exit code is 0.
    let lines: Vec<&str> = eval.lines().collect();
    assert_eq!(lines.len(), 3, "{eval}");
    assert!(lines[0].starts_with("eval engine: not found (install Docker"));
    assert_eq!(
        lines[1],
        "eval image: not checked (not in a Fogón source tree)"
    );
    assert!(lines[2].starts_with("eval token: "));
    assert_eq!(run.stderr, "");
}

/// A `docker` client that answers like a running engine, for the doctor's eval lines.
#[cfg(unix)]
fn running_docker(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join("docker");
    std::fs::write(
        &path,
        "#!/bin/sh\ncase \"$1\" in version) echo 29.5.2;; context) [ \"$2\" = show ] && echo colima || echo unix:///x.sock;; *) exit 1;; esac\n",
    )
    .unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn the_eval_lines_follow_a_running_engine_and_never_change_the_exit_code() {
    let multica = healthy_multica(None);
    let workspace = Workspace::with_file(FILE);
    let bin = tempfile::tempdir().unwrap();
    let docker = running_docker(bin.path());
    let file = workspace.file();
    let mut env = credentials(multica.url()).to_vec();
    env.push(("FOGON_DOCKER", docker.to_str().unwrap()));
    let run = fogon_in(
        workspace.path(),
        &["doctor", "--config", file.to_str().unwrap()],
        &env,
    );
    assert_eq!(run.code, Some(0), "stderr: {}", run.stderr);
    assert!(
        run.stdout
            .contains("eval engine: Docker 29.5.2 (context colima)\n"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("eval image: not checked"));
}

#[test]
fn the_destination_has_no_scheme_path_query_or_token() {
    let server = Server::healthy("fogondev", "{}");
    let workspace = Workspace::with_file(&file_with_url(&format!("{}/prefix", server.url)));
    let run = fogon_in(workspace.path(), &["doctor"], &credentials(&server.url));
    let first = run.stdout.lines().next().unwrap();
    assert_eq!(
        first,
        format!(
            "orchestrator: {} (from factory.yaml)",
            host_port(&server.url)
        )
    );
    assert!(
        !first.contains("prefix") && !first.contains("http"),
        "{first}"
    );
}

#[test]
fn without_config_it_reads_factory_yaml_from_the_current_directory() {
    let multica = healthy_multica(Some("1.0.0"));
    let workspace = Workspace::with_file(FILE);
    let run = fogon_in(workspace.path(), &["doctor"], &credentials(multica.url()));
    assert_eq!(run.code, Some(0), "stderr: {}", run.stderr);
    assert!(run.stdout.contains("(from factory.yaml)"), "{}", run.stdout);
}

#[test]
fn config_is_accepted_before_and_after_the_command() {
    let multica = healthy_multica(None);
    let workspace = Workspace::with_file(FILE);
    let file = workspace.file();
    let elsewhere = tempfile::tempdir().unwrap();
    for args in [
        vec!["--config", file.to_str().unwrap(), "doctor"],
        vec!["doctor", "--config", file.to_str().unwrap()],
    ] {
        let run = fogon_in(elsewhere.path(), &args, &credentials(multica.url()));
        assert_eq!(run.code, Some(0), "{args:?}: {}", run.stderr);
    }
}

#[test]
fn rejected_credentials_fail_with_exit_one() {
    let server = Server::start(|_| Reply::status(401));
    let run = doctor(&Workspace::with_file(FILE), &server.url);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout
            .contains("FAIL orchestrator connection: the orchestrator rejected the credentials\n"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_workspace_that_is_not_listed_fails_with_exit_one() {
    let server = Server::healthy("another", "{}");
    let run = doctor(&Workspace::with_file(FILE), &server.url);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout.contains(
            "FAIL orchestrator connection: workspace 'fogondev' not found, or the account is not a member of it\n"
        ),
        "{}",
        run.stdout
    );
}

#[test]
fn an_unreachable_multica_fails_with_exit_one() {
    let run = doctor(&Workspace::with_file(FILE), &dead_url());
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout
            .contains("FAIL orchestrator connection: orchestrator unreachable: "),
        "stdout: {}",
        run.stdout
    );
}

#[test]
fn an_unexpected_answer_fails_without_echoing_the_body() {
    let server = Server::start(|_| Reply::json(502, "secret-body-text"));
    let run = doctor(&Workspace::with_file(FILE), &server.url);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stdout.contains(
            "FAIL orchestrator connection: unexpected response from the orchestrator: GET /api/workspaces returned HTTP 502\n"
        ),
        "{}",
        run.stdout
    );
}

#[test]
fn with_environment_variables_but_no_file_there_is_no_fallback() {
    let server = Server::healthy("fogondev", "{}");
    let empty = tempfile::tempdir().unwrap();
    let home = tempfile::tempdir().unwrap();
    let home_text = home.path().to_str().unwrap();
    let mut env = credentials(&server.url).to_vec();
    env.push(("HOME", home_text));
    let run = fogon_in(empty.path(), &["doctor"], &env);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stdout, "");
    // The error names both places the file was looked for.
    assert_eq!(
        run.stderr,
        format!(
            "error: factory.yaml not found, nor {home_text}/.fogon/factory.yaml (pass --config <path>, or copy factory.example.yaml)\n"
        )
    );
    assert!(server.requests().is_empty());
}

#[test]
fn a_directory_as_config_fails_without_a_request() {
    let dir = tempfile::tempdir().unwrap();
    let run = fogon_in(
        dir.path(),
        &["doctor", "--config", dir.path().to_str().unwrap()],
        &[],
    );
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("not a regular file"), "{}", run.stderr);
}

#[test]
fn missing_variables_are_all_named_and_nothing_is_requested() {
    let server = Server::healthy("fogondev", "{}");
    let workspace = Workspace::with_file(FILE);
    let file = workspace.file();
    let run = fogon_in(
        workspace.path(),
        &["doctor", "--config", file.to_str().unwrap()],
        &[("MULTICA_WORKSPACE", "  ")],
    );
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stdout, "");
    let path = file.display();
    assert_eq!(
        run.stderr,
        format!(
            "error: {path}: orchestrator.url: environment variable MULTICA_URL is not set\n\
             error: {path}: orchestrator.token: environment variable MULTICA_API_TOKEN is not set\n\
             error: {path}: orchestrator.workspace: environment variable MULTICA_WORKSPACE is not set\n\
             hint: set those variables, or keep the token in the keychain instead: remove the `token:` line from {path},\n  \
             write `url:` and `workspace:` as plain values, and run `fogon login`.\n"
        )
    );
    assert!(server.requests().is_empty());
}

#[test]
fn the_keychain_hint_also_follows_sync_and_never_a_file_that_fails_for_another_reason() {
    let workspace = Workspace::with_file(FILE);
    let file = workspace.file();
    let run = fogon_in(
        workspace.path(),
        &["sync", "--config", file.to_str().unwrap()],
        &[],
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("hint: set those variables"),
        "{}",
        run.stderr
    );

    // Variables set, but another problem: no hint.
    let other = Workspace::with_file(&format!("{FILE}providers: [nope]\n"));
    let file = other.file();
    let run = fogon_in(
        other.path(),
        &["doctor", "--config", file.to_str().unwrap()],
        &credentials("https://multica.example.com"),
    );
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("error: "), "{}", run.stderr);
    assert!(!run.stderr.contains("hint:"), "{}", run.stderr);
}

#[test]
fn an_invalid_file_reports_every_problem_and_sends_no_request() {
    let server = Server::healthy("fogondev", "{}");
    let text = format!(
        "{FILE}providers: [claude-code]\nruntimes:\n  - name: local\nagent_profiles:\n  - name: a\n    provider: claude-code\n    runtime: remote\nprojects:\n  - name: p\n    agent_profile: a\n    repos:\n      - url: https://example.com/p\n        home: true\n"
    );
    let workspace = Workspace::with_file(&text);
    let run = doctor(&workspace, &server.url);
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stdout, "");
    let lines: Vec<&str> = run.stderr.lines().collect();
    assert_eq!(lines.len(), 2, "{}", run.stderr);
    assert!(
        lines[0].ends_with(
            "agent_profiles[0].runtime: unknown runtime \"remote\" (declared runtimes: local)"
        ),
        "{}",
        lines[0]
    );
    assert!(
        lines[1]
            .ends_with("projects[0].agent_profile: unknown agent profile \"a\" (declared: none)"),
        "{}",
        lines[1]
    );
    assert!(lines.iter().all(|line| line.starts_with("error: ")));
    assert!(server.requests().is_empty());
}

#[test]
fn a_malformed_file_is_reported_with_its_line_and_column() {
    let workspace = Workspace::with_file(&format!("{FILE}bogus: 1\n"));
    let run = fogon_in(
        workspace.path(),
        &["doctor"],
        &credentials("http://127.0.0.1:1"),
    );
    assert_eq!(run.code, Some(1));
    assert_eq!(run.stdout, "");
    assert_eq!(
        run.stderr,
        "error: factory.yaml:6:1: unknown field \"bogus\"\n"
    );
}

#[test]
fn a_variable_outside_the_namespace_is_refused_and_not_read() {
    let server = Server::healthy("fogondev", "{}");
    let text = FILE.replace("${MULTICA_API_TOKEN}", "${GITHUB_TOKEN}");
    let workspace = Workspace::with_file(&text);
    let file = workspace.file();
    let mut env = credentials(&server.url).to_vec();
    env.push(("GITHUB_TOKEN", "ghp_distinctive_secret"));
    let run = fogon_in(
        workspace.path(),
        &["doctor", "--config", file.to_str().unwrap()],
        &env,
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains(
            "orchestrator.token: variable GITHUB_TOKEN is outside the allowed namespace (MULTICA_*, FOGON_*)"
        ),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains("ghp_distinctive_secret"));
    assert!(server.requests().is_empty());
}

#[test]
fn a_literal_token_is_refused_without_echoing_it() {
    let text = FILE.replace("${MULTICA_API_TOKEN}", TOKEN);
    let workspace = Workspace::with_file(&text);
    let run = fogon_in(
        workspace.path(),
        &["doctor"],
        &credentials("http://127.0.0.1:1"),
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr
            .contains("orchestrator.token: must be exactly one environment variable reference"),
        "{}",
        run.stderr
    );
}

#[test]
fn parser_errors_never_echo_values_from_the_file() {
    let cases = [
        FILE.replace("${MULTICA_API_TOKEN}", "[distinctive-a]"),
        FILE.replace("${MULTICA_WORKSPACE}", "{k: distinctive-b}"),
        FILE.replace("${MULTICA_API_TOKEN}", "123456789012"),
        "distinctive-c-whole-file-scalar\n".to_owned(),
    ];
    for text in cases {
        let workspace = Workspace::with_file(&text);
        let run = fogon_in(
            workspace.path(),
            &["doctor"],
            &credentials("http://127.0.0.1:1"),
        );
        assert_eq!(run.code, Some(1), "{text}");
        for secret in [
            "distinctive-a",
            "distinctive-b",
            "distinctive-c",
            "123456789012",
        ] {
            assert!(
                !run.stdout.contains(secret) && !run.stderr.contains(secret),
                "{secret}: {}",
                run.stderr
            );
        }
    }
}

#[test]
fn control_characters_from_the_file_never_reach_the_terminal() {
    let text = format!(
        "{FILE}providers: [claude-code]\nruntimes:\n  - name: local\nagent_profiles:\n  - name: \"evil\\e[31m\\nname\"\n    provider: claude-code\n    runtime: local\n  - name: ok\n    provider: claude-code\n    runtime: \"{}\"\n",
        "r".repeat(200)
    );
    let workspace = Workspace::with_file(&text);
    let run = fogon_in(
        workspace.path(),
        &["doctor"],
        &credentials("http://127.0.0.1:1"),
    );
    assert_eq!(run.code, Some(1));
    assert!(
        !run.stderr.bytes().any(|b| b == 0x1b || b == b'\r'),
        "{:?}",
        run.stderr
    );
    assert_eq!(run.stderr.lines().count(), 2, "{:?}", run.stderr);
    assert!(run.stderr.contains("\\u{1b}"), "{}", run.stderr);
    assert!(
        run.stderr.contains(&format!("{}…", "r".repeat(64))),
        "{}",
        run.stderr
    );
    assert!(!run.stderr.contains(&"r".repeat(65)), "{}", run.stderr);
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
        let workspace = Workspace::with_file(&file_with_url("${MULTICA_URL}"));
        let run = fogon_in(workspace.path(), &["doctor"], &credentials(url));
        assert_eq!(run.code, Some(1), "{url}");
        assert_eq!(run.stdout, "");
        assert!(
            run.stderr
                .starts_with("error: factory.yaml: orchestrator.url is invalid: "),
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
    let workspace = Workspace::with_file(FILE);
    for (token, slug, name) in [
        ("tok\r\nen", "fogondev", "orchestrator.token"),
        (TOKEN, "fogon\r\ndev", "orchestrator.workspace"),
    ] {
        let run = fogon_in(
            workspace.path(),
            &["doctor"],
            &[
                ("MULTICA_URL", &server.url),
                ("MULTICA_API_TOKEN", token),
                ("MULTICA_WORKSPACE", slug),
            ],
        );
        assert_eq!(run.code, Some(1));
        assert!(
            run.stderr
                .starts_with(&format!("error: factory.yaml: {name} is invalid")),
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
    let workspace = Workspace::with_file(FILE);
    let keychain = tempfile::tempdir().unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .current_dir(workspace.path())
        .arg("doctor")
        .env("FOGON_TEST_CREDENTIAL_STORE", keychain.path())
        .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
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
fn the_help_describes_config_and_doctor_without_the_old_variables() {
    let dir = tempfile::tempdir().unwrap();
    let run = fogon_in(dir.path(), &["--help"], &[]);
    assert_eq!(run.code, Some(0));
    assert!(run.stdout.contains("doctor"), "{}", run.stdout);
    assert!(run.stdout.contains("--config"), "{}", run.stdout);

    let run = fogon_in(dir.path(), &["doctor", "--help"], &[]);
    assert_eq!(run.code, Some(0));
    assert!(run.stdout.contains("Multica"), "{}", run.stdout);
    assert!(run.stdout.contains("factory.yaml"), "{}", run.stdout);
    assert!(!run.stdout.contains("MULTICA_"), "{}", run.stdout);
}
