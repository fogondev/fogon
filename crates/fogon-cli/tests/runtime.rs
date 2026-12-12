//! `fogon runtime register|status|serve`: the token goes to the keychain and nowhere else, a URL
//! that is not https (loopback aside) is refused with its reason, and a registration is not
//! spent on a keychain that cannot keep the answer. Serving finds the token in the keychain, else
//! in a systemd credential, else in a file given with `--token-file` (D143).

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
    register_with(machine, url, name, token, &[])
}

fn register_with(
    machine: &Machine,
    url: &str,
    name: &str,
    token: &str,
    extra: &[&str],
) -> std::process::Output {
    let mut args = vec![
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
    ];
    args.extend_from_slice(extra);
    machine.run(&args, &format!("{token}\n"))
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
    // The runtime's token and its private key for secrets (S6).
    assert_eq!(kept.len(), 2, "two entries in the keychain");
    let key_entry = kept
        .iter()
        .find(|entry| entry.starts_with("AGE-SECRET-KEY-1"))
        .expect("the private key");
    assert!(!said.contains(key_entry.as_str()), "{said}");
    let runtime_token = kept.iter().find(|entry| *entry != key_entry).unwrap();
    assert!(runtime_token.len() >= 32);
    assert_ne!(runtime_token, &token, "the registration token was traded");
    assert!(!said.contains(runtime_token.as_str()), "{said}");
    assert!(!said.contains(&token), "{said}");

    // Nothing on disk carries a secret.
    let file = std::fs::read_to_string(machine.home.path().join(".fogon/runtime.json")).unwrap();
    assert!(
        !file.contains(runtime_token.as_str())
            && !file.contains(key_entry.as_str())
            && !file.contains(&token),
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

// ---- The credential chain of `runtime serve` (D143) ----

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, Instant};

fn write_token(dir: &Path, name: &str, content: &str, mode: u32) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, content).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    path
}

/// `fogon runtime serve` against `url`, with `extra` arguments and environment; it stops by
/// itself when it fails, else after `wait`. Returns the exit code (None when it was still
/// serving) and everything it printed.
fn serve_for(
    machine: &Machine,
    url: &str,
    extra: &[&str],
    env: &[(&str, &Path)],
    wait: Duration,
) -> (Option<i32>, String) {
    let mut command = machine.command();
    command
        .args([
            "runtime",
            "serve",
            "--orchestrator",
            url,
            "--name",
            "box",
            "--launcher",
            "host",
        ])
        .args(extra)
        .envs(env.iter().copied())
        .stdin(Stdio::null());
    let mut child = command.spawn().unwrap();
    let deadline = Instant::now() + wait;
    let mut code = None;
    while Instant::now() < deadline {
        if let Some(status) = child.try_wait().unwrap() {
            code = Some(status.code().unwrap_or(-1));
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if code.is_none() {
        let _ = child.kill();
    }
    let out = child.wait_with_output().unwrap();
    (code, format!("{}{}", text(&out.stdout), text(&out.stderr)))
}

const DEAD: &str = "http://127.0.0.1:9";

#[test]
fn serving_with_no_token_anywhere_lists_the_three_ways() {
    let machine = Machine::new();
    let (code, said) = serve_for(&machine, DEAD, &[], &[], Duration::from_secs(10));
    assert_eq!(code, Some(1), "{said}");
    for needle in [
        "fogon runtime register",
        "LoadCredential=fogon-runtime-token",
        "--token-file",
    ] {
        assert!(said.contains(needle), "{needle}: {said}");
    }
}

#[test]
fn a_token_file_is_never_read_unless_it_is_passed() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    // Where a default would be looked for.
    write_token(dir.path(), "token", "tok-in-a-default-place", 0o600);
    std::fs::create_dir_all(machine.home.path().join(".fogon")).unwrap();
    write_token(
        &machine.home.path().join(".fogon"),
        "runtime.token",
        "tok-in-a-default-place",
        0o600,
    );
    let (code, said) = serve_for(&machine, DEAD, &[], &[], Duration::from_secs(10));
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("--token-file"), "{said}");
}

#[test]
fn a_token_file_with_mode_0644_is_refused_saying_so() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let file = write_token(dir.path(), "t", "tok-secret-644\n", 0o644);
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &["--token-file", file.to_str().unwrap()],
        &[],
        Duration::from_secs(10),
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(
        said.contains("0644") && said.contains("chmod 600"),
        "{said}"
    );
    assert!(!said.contains("tok-secret-644"), "{said}");
}

#[test]
fn a_symlink_and_a_directory_are_refused_as_token_files() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let real = write_token(dir.path(), "real", "tok-secret-link\n", 0o600);
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &["--token-file", link.to_str().unwrap()],
        &[],
        Duration::from_secs(10),
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("symbolic link"), "{said}");
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &["--token-file", dir.path().to_str().unwrap()],
        &[],
        Duration::from_secs(10),
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("directory"), "{said}");
}

#[test]
fn a_token_file_with_a_trailing_newline_serves_and_the_token_never_shows_on_a_failed_connection() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let file = write_token(dir.path(), "t", "tok-secret-file-0123456789\n", 0o600);
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &["--token-file", file.to_str().unwrap()],
        &[],
        Duration::from_secs(3),
    );
    assert!(said.contains("serving"), "it got past the token: {said}");
    assert_ne!(code, Some(2), "{said}");
    assert!(!said.contains("tok-secret-file-0123456789"), "{said}");
}

#[test]
fn a_systemd_credential_serves_when_the_keychain_has_nothing() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    write_token(
        dir.path(),
        "fogon-runtime-token",
        "tok-secret-systemd-0123\n",
        0o400,
    );
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &[],
        &[("CREDENTIALS_DIRECTORY", dir.path())],
        Duration::from_secs(3),
    );
    assert!(said.contains("serving"), "{said}");
    assert_ne!(code, Some(2), "{said}");
    assert!(!said.contains("tok-secret-systemd-0123"), "{said}");
}

#[test]
fn the_keychain_token_still_serves_and_wins_over_a_token_file() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);
    let out = register(&machine, &server.url, "mac", &token);
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    // A token file that would be refused is not even looked at: the keychain answered.
    let bad = write_token(dir.path(), "bad", "other\n", 0o644);
    let (code, said) = serve_for_registered(&machine, &["--token-file", bad.to_str().unwrap()]);
    assert_ne!(code, Some(1), "{said}");
    assert!(said.contains("runtime mac serving"), "{said}");
    assert!(!said.contains("0644"), "{said}");
}

fn serve_for_registered(machine: &Machine, extra: &[&str]) -> (Option<i32>, String) {
    let mut command = machine.command();
    command.args(["runtime", "serve"]).args(extra);
    let mut child = command.spawn().unwrap();
    std::thread::sleep(Duration::from_secs(3));
    let code = child.try_wait().unwrap().and_then(|s| s.code());
    if code.is_none() {
        let _ = child.kill();
    }
    let out = child.wait_with_output().unwrap();
    (code, format!("{}{}", text(&out.stdout), text(&out.stderr)))
}

#[test]
fn without_a_keychain_register_stops_before_spending_the_token_and_shows_both_ways_to_keep_it() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);
    let mut command = machine.command();
    command
        .args([
            "runtime",
            "register",
            "--orchestrator",
            &server.url,
            "--name",
            "box",
            "--launcher",
            "host",
            "--token-stdin",
        ])
        .env("FOGON_TEST_CREDENTIAL_STORE_FAIL", "unavailable")
        .stdin(Stdio::piped());
    let mut child = command.spawn().unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        format!("{token}\n").as_bytes(),
    )
    .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let said = text(&out.stderr);
    for needle in [
        "--save-token /etc/fogon/runtime-token",
        "systemd-creds encrypt --name=fogon-runtime-token",
    ] {
        assert!(said.contains(needle), "{needle}: {said}");
    }
    assert!(!said.contains("--print-token"), "{said}");
}

fn register_unkeyed(machine: &Machine, url: &str, token: &str, save: &str) -> std::process::Output {
    register_unkeyed_with(machine, url, token, save, &[])
}

fn register_unkeyed_with(
    machine: &Machine,
    url: &str,
    token: &str,
    save: &str,
    extra: &[&str],
) -> std::process::Output {
    let mut command = machine.command();
    command
        .args([
            "runtime",
            "register",
            "--orchestrator",
            url,
            "--name",
            "box",
            "--launcher",
            "host",
            "--token-stdin",
            "--save-token",
            save,
        ])
        .args(extra)
        .env("FOGON_TEST_CREDENTIAL_STORE_FAIL", "unavailable")
        .stdin(Stdio::piped());
    let mut child = command.spawn().unwrap();
    std::io::Write::write_all(
        &mut child.stdin.take().unwrap(),
        format!("{token}\n").as_bytes(),
    )
    .unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn save_token_to_a_path_writes_a_0600_file_that_serves_through_token_file() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);
    let path = dir.path().join("runtime-token");
    let out = register_unkeyed(&machine, &server.url, &token, path.to_str().unwrap());
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let saved = std::fs::read_to_string(&path).unwrap();
    let runtime_token = saved.trim();
    assert!(runtime_token.len() >= 32 && saved.ends_with('\n'));
    assert_eq!(
        std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let said = format!("{}{}", text(&out.stdout), text(&out.stderr));
    assert!(!said.contains(runtime_token), "{said}");
    assert!(said.contains(path.to_str().unwrap()), "{said}");
    assert_eq!(machine.keychain_entries().len(), 0);
    assert!(machine.home.path().join(".fogon/runtime.json").exists());
    let status = machine.run(
        &["runtime", "status", "--token-file", path.to_str().unwrap()],
        "",
    );
    assert_eq!(status.status.code(), Some(0), "{}", text(&status.stderr));
    assert!(text(&status.stdout).contains("from the token file"));
}

#[test]
fn save_token_to_an_existing_path_is_refused_before_the_registration_is_spent() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);
    let path = dir.path().join("runtime-token");
    std::fs::write(&path, "precious\n").unwrap();
    let out = register_unkeyed(&machine, &server.url, &token, path.to_str().unwrap());
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    let said = text(&out.stderr);
    assert!(
        said.contains("already exists") && said.contains("nothing was registered"),
        "{said}"
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "precious\n");
    assert!(!machine.home.path().join(".fogon/runtime.json").exists());
    // The one-time registration token is still good.
    let again = register_unkeyed(
        &machine,
        &server.url,
        &token,
        dir.path().join("other").to_str().unwrap(),
    );
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    // A missing parent directory is refused the same way, before registering.
    let machine2 = Machine::new();
    let token2 = registration_token(&machine2, &server);
    let missing = dir.path().join("no-such-dir/token");
    let out = register_unkeyed(&machine2, &server.url, &token2, missing.to_str().unwrap());
    assert_eq!(out.status.code(), Some(1));
    assert!(
        text(&out.stderr).contains("nothing was registered"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_token_file_that_cannot_be_created_is_found_out_before_the_registration_is_spent() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);
    // The same path for the key and the token: the key takes it, the token could not.
    let same = dir.path().join("runtime-secret");
    let same = same.to_str().unwrap();
    let out = register_unkeyed_with(&machine, &server.url, &token, same, &["--key-file", same]);
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("nothing was registered"),
        "{}",
        text(&out.stderr)
    );
    assert!(!machine.home.path().join(".fogon/runtime.json").exists());
    // A directory nobody may write to: found out before registering, and nothing is left behind.
    let locked = dir.path().join("locked");
    std::fs::create_dir(&locked).unwrap();
    std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o500)).unwrap();
    let inside = locked.join("runtime-token");
    let out = register_unkeyed(&machine, &server.url, &token, inside.to_str().unwrap());
    std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out.stderr));
    assert!(
        text(&out.stderr).contains("nothing was registered"),
        "{}",
        text(&out.stderr)
    );
    assert!(!inside.exists());
    // The one-time registration token was never spent.
    let again = register_unkeyed(
        &machine,
        &server.url,
        &token,
        dir.path().join("fine").to_str().unwrap(),
    );
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
}

#[test]
fn save_token_dash_prints_only_the_token_on_a_stdout_that_is_not_a_terminal() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    let token = registration_token(&machine, &server);
    let out = register_unkeyed(&machine, &server.url, &token, "-");
    assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
    let printed = text(&out.stdout);
    let runtime_token = printed.trim();
    assert!(runtime_token.len() >= 32 && !runtime_token.contains(char::is_whitespace));
    let said = text(&out.stderr);
    assert!(!said.contains(runtime_token), "{said}");
    assert!(
        said.contains("LoadCredentialEncrypted=fogon-runtime-token")
            && said.contains("--token-file"),
        "{said}"
    );
    assert_eq!(machine.keychain_entries().len(), 0);
    let file = write_token(dir.path(), "t", &format!("{runtime_token}\n"), 0o600);
    let status = machine.run(
        &["runtime", "status", "--token-file", file.to_str().unwrap()],
        "",
    );
    assert_eq!(status.status.code(), Some(0), "{}", text(&status.stderr));
}

#[test]
fn print_token_is_not_a_flag_any_more() {
    let machine = Machine::new();
    let out = machine.run(
        &[
            "runtime",
            "register",
            "--orchestrator",
            "https://example.test",
            "--name",
            "box",
            "--token-stdin",
            "--print-token",
        ],
        "x\n",
    );
    assert_eq!(out.status.code(), Some(2));
    assert!(
        text(&out.stderr).contains("--print-token"),
        "{}",
        text(&out.stderr)
    );
}

#[test]
fn a_fifo_as_the_token_file_is_refused_without_hanging() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let fifo = dir.path().join("fifo");
    make_fifo(&fifo);
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &["--token-file", fifo.to_str().unwrap()],
        &[],
        Duration::from_secs(10),
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("not a regular file"), "{said}");
}

#[test]
fn a_fifo_or_a_symlink_as_the_systemd_credential_is_refused_without_hanging() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    make_fifo(&dir.path().join("fogon-runtime-token"));
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &[],
        &[("CREDENTIALS_DIRECTORY", dir.path())],
        Duration::from_secs(10),
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("not a regular file"), "{said}");

    let linked = tempfile::tempdir().unwrap();
    let real = write_token(linked.path(), "real", "tok-secret-link\n", 0o400);
    std::os::unix::fs::symlink(&real, linked.path().join("fogon-runtime-token")).unwrap();
    let (code, said) = serve_for(
        &machine,
        DEAD,
        &[],
        &[("CREDENTIALS_DIRECTORY", linked.path())],
        Duration::from_secs(10),
    );
    assert_eq!(code, Some(1), "{said}");
    assert!(said.contains("symbolic link"), "{said}");
}

fn make_fifo(path: &Path) {
    let status = std::process::Command::new("mkfifo")
        .arg(path)
        .status()
        .unwrap();
    assert!(status.success());
}
