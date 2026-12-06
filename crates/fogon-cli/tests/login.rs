//! `fogon login`, `fogon logout` and the token taken from the keychain, as a user runs them, against
//! the Multica emulator and the directory-backed test keychain (`test-credential-store`).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::json;

/// A distinctive value, so a leak is easy to find.
const TOKEN: &str = "mul_dummy_T0KEN_for_the_login_tests";
const OTHER_TOKEN: &str = "mul_dummy_SPARE_for_the_login_tests";

/// The file of a user that keeps the token in the keychain.
const FILE: &str =
    "orchestrator:\n  type: multica\n  url: ${MULTICA_URL}\n  workspace: ${MULTICA_WORKSPACE}\n";

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// An empty `HOME`, a keychain directory, and the emulator.
struct Setup {
    home: tempfile::TempDir,
    keychain: tempfile::TempDir,
    multica: Emulator,
}

impl Setup {
    fn new() -> Self {
        let seed = json!({
            "token": TOKEN,
            "workspace": {"id": "00000000-0000-4000-8000-000000000001", "slug": "acme"},
            "server_version": "v0.11.2",
            "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}]
        });
        let seed = Seed::from_json(&seed.to_string()).expect("the seed is valid");
        Self {
            home: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
            multica: Emulator::start(seed).expect("the emulator starts"),
        }
    }

    fn url(&self) -> &str {
        self.multica.url()
    }

    fn host(&self) -> &str {
        self.url().strip_prefix("http://").unwrap()
    }

    fn requests(&self) -> usize {
        self.multica.log()["requests"].as_array().unwrap().len()
    }

    /// `~/.fogon/factory.yaml`, as the file of a user that never wrote a token in it.
    fn write_machine_file(&self) {
        let dir = self.home.path().join(".fogon");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("factory.yaml"), FILE).unwrap();
    }

    fn run(&self, args: &[&str], stdin: &str, env: &[(&str, &str)]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .current_dir(self.home.path())
            .args(args)
            .env("HOME", self.home.path())
            .env("FOGON_TEST_CREDENTIAL_STORE", self.keychain.path())
            .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
            .env_remove("MULTICA_API_TOKEN")
            .env("MULTICA_URL", self.url())
            .env("MULTICA_WORKSPACE", "acme")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (name, value) in env {
            command.env(name, value);
        }
        let mut child = command.spawn().expect("the binary runs");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(stdin.as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        let run = Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        for secret in [TOKEN, OTHER_TOKEN] {
            assert!(!run.stdout.contains(secret), "stdout: {}", run.stdout);
            assert!(!run.stderr.contains(secret), "stderr: {}", run.stderr);
            assert!(
                !found_in(self.home.path(), secret),
                "a file under HOME holds the token"
            );
        }
        run
    }

    fn login(&self, token: &str) -> Run {
        let args = [
            "login",
            "--url",
            self.url(),
            "--workspace",
            "acme",
            "--token-stdin",
            "--no-input",
        ];
        self.run(&args, &format!("{token}\n"), &[])
    }

    /// The operations the test keychain was asked, in order.
    fn keychain_calls(&self) -> Vec<String> {
        std::fs::read_to_string(self.keychain.path().join("calls.log"))
            .unwrap_or_default()
            .lines()
            // The doctor also reads the eval token, a different entry: not what these tests watch.
            .filter(|line| !line.ends_with("dev.fogon.eval"))
            .map(str::to_owned)
            .collect()
    }

    fn stored(&self) -> Vec<String> {
        std::fs::read_dir(self.keychain.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("entry-"))
            .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
            .collect()
    }
}

/// Whether any file under `dir` contains `needle`.
fn found_in(dir: &Path, needle: &str) -> bool {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| {
            let path = entry.path();
            if path.is_dir() {
                found_in(&path, needle)
            } else {
                std::fs::read(&path)
                    .is_ok_and(|bytes| String::from_utf8_lossy(&bytes).contains(needle))
            }
        })
}

#[test]
fn a_valid_token_is_checked_and_stored() {
    let setup = Setup::new();
    let run = setup.login(TOKEN);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(
        run.stdout,
        format!(
            "orchestrator: {}\nok   Multica 0.11.2, workspace acme\nToken stored in the test keychain.\n",
            setup.host()
        )
    );
    assert_eq!(setup.stored(), [TOKEN]);
}

#[test]
fn a_rejected_token_stores_nothing() {
    let setup = Setup::new();
    let run = setup.login(OTHER_TOKEN);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr
            .contains("the orchestrator rejected the credentials"),
        "{}",
        run.stderr
    );
    assert_eq!(setup.stored(), Vec::<String>::new());
}

#[test]
fn an_unknown_workspace_stores_nothing() {
    let setup = Setup::new();
    let args = [
        "login",
        "--url",
        setup.url(),
        "--workspace",
        "nowhere",
        "--token-stdin",
    ];
    let run = setup.run(&args, &format!("{TOKEN}\n"), &[]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("workspace 'nowhere' not found"),
        "{}",
        run.stderr
    );
    assert_eq!(setup.stored(), Vec::<String>::new());
}

#[test]
fn without_a_token_source_it_is_a_usage_error_and_nothing_is_sent() {
    let setup = Setup::new();
    let args = [
        "login",
        "--url",
        setup.url(),
        "--workspace",
        "acme",
        "--no-input",
    ];
    let run = setup.run(&args, "", &[]);
    assert_eq!(run.code, Some(2));
    assert!(
        run.stderr
            .contains("read from a prompt or with --token-stdin"),
        "{}",
        run.stderr
    );
    assert_eq!(setup.requests(), 0);
    assert_eq!(setup.stored(), Vec::<String>::new());
}

#[test]
fn a_missing_url_or_workspace_names_the_flag() {
    let setup = Setup::new();
    let run = setup.run(
        &["login", "--no-input", "--token-stdin"],
        &format!("{TOKEN}\n"),
        &[],
    );
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("--url"), "{}", run.stderr);
    let args = ["login", "--url", setup.url(), "--no-input", "--token-stdin"];
    let run = setup.run(&args, &format!("{TOKEN}\n"), &[]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("--workspace"), "{}", run.stderr);
    assert_eq!(setup.requests(), 0);
}

#[test]
fn an_empty_line_is_a_usage_error() {
    let setup = Setup::new();
    for stdin in ["\n", "\r\n", ""] {
        let args = [
            "login",
            "--url",
            setup.url(),
            "--workspace",
            "acme",
            "--token-stdin",
        ];
        let run = setup.run(&args, stdin, &[]);
        assert_eq!(run.code, Some(2), "{stdin:?}");
    }
    assert_eq!(setup.requests(), 0);
}

#[test]
fn a_second_login_replaces_the_entry_and_says_so() {
    let setup = Setup::new();
    assert_eq!(setup.login(TOKEN).code, Some(0));
    let run = setup.login(TOKEN);
    assert_eq!(run.code, Some(0));
    assert!(
        run.stdout
            .ends_with("Token stored in the test keychain (replaced the previous one).\n")
    );
    assert_eq!(setup.stored().len(), 1);
}

#[test]
fn the_url_and_workspace_come_from_the_file_and_a_variable_is_noted() {
    let setup = Setup::new();
    let dir = setup.home.path().join("work");
    std::fs::create_dir_all(&dir).unwrap();
    let file = FILE.replace("  workspace", "  token: ${MULTICA_API_TOKEN}\n  workspace");
    std::fs::write(dir.join("factory.yaml"), file).unwrap();
    let config = dir.join("factory.yaml");
    let run = setup.run(
        &[
            "login",
            "--config",
            config.to_str().unwrap(),
            "--token-stdin",
            "--no-input",
        ],
        &format!("{TOKEN}\n"),
        &[],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    // AC 8: where the URL came from is said first, then the note.
    assert!(
        run.stdout.starts_with(&format!(
            "orchestrator: {} (from {})\nnote: factory.yaml takes the token from ${{MULTICA_API_TOKEN}}; the stored token is used only without that line\n",
            setup.host(),
            config.display()
        )),
        "{}",
        run.stdout
    );
    assert_eq!(run.stdout.matches("orchestrator:").count(), 1);
}

#[test]
fn the_orchestrator_is_said_before_the_token_is_read() {
    let setup = Setup::new();
    let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .current_dir(setup.home.path())
        .args(["login", "--url", setup.url(), "--workspace", "acme"])
        .args(["--token-stdin", "--no-input"])
        .env("HOME", setup.home.path())
        .env("FOGON_TEST_CREDENTIAL_STORE", setup.keychain.path())
        .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the binary runs");
    // The token is not sent yet: if the line came only after reading it, this would wait forever.
    let mut stdout = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    std::io::BufRead::read_line(&mut stdout, &mut first).unwrap();
    assert_eq!(first, format!("orchestrator: {}\n", setup.host()));
    let mut stdin = child.stdin.take().unwrap();
    writeln!(stdin, "{TOKEN}").unwrap();
    drop(stdin);
    let status = child.wait().unwrap();
    assert_eq!(status.code(), Some(0));
}

#[test]
fn the_test_keychain_is_announced_once_on_stderr() {
    let setup = Setup::new();
    let login = setup.login(TOKEN);
    let logout = setup.run(&["logout", "--url", setup.url()], "", &[]);
    for run in [login, logout] {
        let count = run
            .stderr
            .matches("warning: using the test keychain in ")
            .count();
        assert_eq!(count, 1, "{}", run.stderr);
        assert!(
            run.stderr
                .starts_with("warning: using the test keychain in ")
                && run.stderr.contains("tokens are stored as plain files"),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn a_file_that_cannot_be_loaded_is_said_before_anything_is_asked() {
    let setup = Setup::new();
    let config = setup.home.path().join("factory.yaml");
    std::fs::write(
        &config,
        FILE.replace("MULTICA_URL", "MULTICA_UNSET_URL")
            .replace("MULTICA_WORKSPACE", "MULTICA_UNSET_WORKSPACE"),
    )
    .unwrap();
    let path = config.display();
    let warning =
        format!("warning: {path} cannot be loaded, so its URL and workspace are not used:");

    // Without the flags there is nothing to continue with: a usage error, after the warning.
    let run = setup.run(
        &["login", "--config", config.to_str().unwrap(), "--no-input"],
        "",
        &[],
    );
    assert_eq!(run.code, Some(2), "{}", run.stderr);
    for expected in [
        warning.as_str(),
        "  orchestrator.url: environment variable MULTICA_UNSET_URL is not set",
        "  orchestrator.workspace: environment variable MULTICA_UNSET_WORKSPACE is not set",
        &format!(
            "hint: the token that `fogon login` stores is used only when {path} has no `token:` line."
        ),
        "  `token:` line and write `url:` and `workspace:` as plain values; or set the variables the file names.",
    ] {
        assert!(run.stderr.contains(expected), "{expected}\n{}", run.stderr);
    }
    assert!(
        run.stderr.find(&warning).unwrap() < run.stderr.find("error: --url is required").unwrap()
    );

    // With the flags it still stores the token.
    let run = setup.run(
        &[
            "login",
            "--config",
            config.to_str().unwrap(),
            "--url",
            setup.url(),
            "--workspace",
            "acme",
            "--token-stdin",
            "--no-input",
        ],
        &format!("{TOKEN}\n"),
        &[],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stderr.contains(&warning));
    assert_eq!(setup.stored(), [TOKEN]);

    // No file, no warning.
    let setup = Setup::new();
    let run = setup.login(TOKEN);
    assert_eq!(run.code, Some(0));
    assert!(!run.stderr.contains("cannot be loaded"), "{}", run.stderr);
}

#[test]
fn the_token_stdin_help_never_suggests_echo() {
    let setup = Setup::new();
    let run = setup.run(&["login", "--help"], "", &[]);
    let help = run.stdout.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        help.contains("fogon login --token-stdin < token-file"),
        "{help}"
    );
    assert!(help.contains("Never `echo` the token"), "{help}");
    assert!(!help.contains("echo $TOKEN"));
}

#[test]
fn logout_removes_the_entry_and_a_second_one_says_nothing_is_stored() {
    let setup = Setup::new();
    assert_eq!(setup.login(TOKEN).code, Some(0));
    let before = setup.requests();
    let run = setup.run(&["logout", "--url", setup.url()], "", &[]);
    assert_eq!(run.code, Some(0));
    assert_eq!(
        run.stdout,
        format!(
            "Removed the Multica token for {} from the test keychain.\n",
            setup.host()
        )
    );
    let run = setup.run(&["logout", "--url", setup.url()], "", &[]);
    assert_eq!(run.code, Some(0));
    assert_eq!(
        run.stdout,
        format!("No Multica token stored for {}.\n", setup.host())
    );
    assert_eq!(setup.requests(), before, "logout never contacts Multica");
    assert_eq!(setup.stored(), Vec::<String>::new());
}

#[test]
fn logout_without_a_url_or_a_file_is_a_usage_error() {
    let setup = Setup::new();
    let run = setup.run(&["logout"], "", &[]);
    assert_eq!(run.code, Some(2));
    assert!(run.stderr.contains("--url"), "{}", run.stderr);
}

#[test]
fn no_help_lists_a_token_option() {
    let setup = Setup::new();
    for args in [&["--help"][..], &["login", "--help"], &["logout", "--help"]] {
        let run = setup.run(args, "", &[]);
        assert!(!run.stdout.contains("--token "), "{args:?}: {}", run.stdout);
        assert!(!run.stdout.contains("--token="), "{args:?}: {}", run.stdout);
    }
    let run = setup.run(&["login", "--help"], "", &[]);
    assert!(run.stdout.contains("--token-stdin"));
}

#[test]
fn a_stored_token_authenticates_doctor_and_sync() {
    let setup = Setup::new();
    setup.write_machine_file();
    assert_eq!(setup.login(TOKEN).code, Some(0));
    let run = setup.run(&["doctor"], "", &[]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("credentials: token from the test keychain\n"),
        "{}",
        run.stdout
    );
    let run = setup.run(
        &[
            "sync",
            "--state",
            setup.home.path().join("s.db").to_str().unwrap(),
        ],
        "",
        &[],
    );
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert_eq!(setup.multica.log()["unexpected"], json!([]));
}

#[test]
fn without_a_stored_token_doctor_says_how_to_log_in_and_sends_nothing() {
    let setup = Setup::new();
    setup.write_machine_file();
    let run = setup.run(&["doctor"], "", &[]);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains(&format!(
            "error: no Multica token for {}: run 'fogon login'",
            setup.host()
        )),
        "{}",
        run.stderr
    );
    assert_eq!(setup.requests(), 0);
}

#[test]
fn a_variable_in_the_file_wins_and_the_keychain_is_not_read() {
    let setup = Setup::new();
    let file = setup.home.path().join("factory.yaml");
    std::fs::write(
        &file,
        FILE.replace("  workspace", "  token: ${MULTICA_API_TOKEN}\n  workspace"),
    )
    .unwrap();
    // A token of the same URL in the keychain is ignored: the emulator only accepts the variable's.
    let mut hex = String::new();
    for byte in setup.url().bytes() {
        write!(hex, "{byte:02x}").unwrap();
    }
    std::fs::write(
        setup.keychain.path().join(format!("entry-{hex}")),
        OTHER_TOKEN,
    )
    .unwrap();
    let calls = setup.keychain_calls().len();
    let run = setup.run(&["doctor"], "", &[("MULTICA_API_TOKEN", TOKEN)]);
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("credentials: token from environment variable MULTICA_API_TOKEN\n")
    );
    assert_eq!(setup.keychain_calls().len(), calls, "the keychain was read");
}

#[test]
fn a_report_from_the_state_alone_never_reads_the_keychain() {
    let setup = Setup::new();
    setup.write_machine_file();
    let state = setup.home.path().join("state.db");
    let run = setup.run(
        &["stats", "--no-collect", "--state", state.to_str().unwrap()],
        "",
        &[],
    );
    assert_ne!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert_eq!(setup.keychain_calls(), Vec::<String>::new());
}

#[test]
fn a_keychain_that_fails_stops_doctor_before_any_request() {
    let setup = Setup::new();
    setup.write_machine_file();
    let run = setup.run(
        &["doctor"],
        "",
        &[("FOGON_TEST_CREDENTIAL_STORE_FAIL", "unavailable")],
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains(
            "error: cannot read the token from the test keychain: the keychain is not available"
        ),
        "{}",
        run.stderr
    );
    assert_eq!(setup.requests(), 0);
}

#[test]
fn a_keychain_that_fails_stops_login_without_storing() {
    let setup = Setup::new();
    let args = [
        "login",
        "--url",
        setup.url(),
        "--workspace",
        "acme",
        "--token-stdin",
    ];
    let run = setup.run(
        &args,
        &format!("{TOKEN}\n"),
        &[("FOGON_TEST_CREDENTIAL_STORE_FAIL", "denied")],
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr
            .contains("cannot store the token in the test keychain: access was denied"),
        "{}",
        run.stderr
    );
}

/// The output of a process running in a pseudo-terminal, collected by a thread.
struct Screen(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl Screen {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    /// Waits until `needle` is on screen; fails the test (instead of hanging it) after 20 s.
    fn wait_for(&self, needle: &str) {
        let start = std::time::Instant::now();
        while !self.text().contains(needle) {
            assert!(
                start.elapsed() < std::time::Duration::from_secs(20),
                "timed out waiting for {needle:?}; screen so far:\n{}",
                self.text()
            );
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// `script` runs the command with a pseudo-terminal as its stdin, stdout and stderr.
fn in_a_terminal(program: &str, args: &[&str]) -> Command {
    let mut command = Command::new("script");
    if cfg!(target_os = "macos") {
        command.args(["-q", "/dev/null", program]).args(args);
    } else {
        let line = std::iter::once(program)
            .chain(args.iter().copied())
            .collect::<Vec<_>>()
            .join(" ");
        command.args(["-qec", &line, "/dev/null"]);
    }
    command
}

/// The regression of the first manual run: in a real terminal `fogon login` printed the first
/// question and then waited for itself on the stdin lock.
#[test]
fn login_in_a_terminal_asks_url_workspace_and_token_and_stores_it() {
    let setup = Setup::new();
    let mut command = in_a_terminal(env!("CARGO_BIN_EXE_fogon"), &["login"]);
    command
        .current_dir(setup.home.path())
        .env("HOME", setup.home.path())
        .env("FOGON_TEST_CREDENTIAL_STORE", setup.keychain.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().expect("`script` runs");
    let screen = Screen(std::sync::Arc::default());
    let mut stdout = child.stdout.take().unwrap();
    let sink = std::sync::Arc::clone(&screen.0);
    let reader = std::thread::spawn(move || {
        let mut chunk = [0u8; 1024];
        while let Ok(read) = std::io::Read::read(&mut stdout, &mut chunk) {
            if read == 0 {
                break;
            }
            sink.lock().unwrap().extend_from_slice(&chunk[..read]);
        }
    });
    let mut keys = child.stdin.take().unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        screen.wait_for("Multica URL: ");
        writeln!(keys, "{}", setup.url()).unwrap();
        screen.wait_for("Multica workspace (slug): ");
        writeln!(keys, "acme").unwrap();
        screen.wait_for(&format!("Multica token for {}: ", setup.host()));
        writeln!(keys, "{TOKEN}").unwrap();
        screen.wait_for("Token stored in the test keychain.");
    }));
    if outcome.is_err() {
        child.kill().unwrap();
    }
    drop(keys);
    child.wait().unwrap();
    reader.join().unwrap();
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
    let shown = screen.text();
    assert!(
        shown.contains("ok   Multica 0.11.2, workspace acme"),
        "{shown}"
    );
    assert!(!shown.contains(TOKEN), "the token was echoed:\n{shown}");
    assert_eq!(setup.stored(), [TOKEN]);
}
