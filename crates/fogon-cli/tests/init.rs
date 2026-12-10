//! `fogon init` as a user runs it: from an empty `HOME`, against the Multica emulator and the
//! directory-backed test keychain (`test-credential-store`).

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::json;

/// A distinctive value, so a leak is easy to find.
const TOKEN: &str = "mul_dummy_T0KEN_for_the_init_tests";
const OTHER_TOKEN: &str = "mul_dummy_SPARE_for_the_init_tests";

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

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
            "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}],
            "runtimes": [{
                "id": "00000000-0000-4000-8000-0000000000a1",
                "daemon_id": "00000000-0000-4000-8000-0000000000d1",
                "name": "Claude (m1)", "custom_name": null,
                "provider": "claude", "runtime_mode": "local", "status": "online"
            }]
        });
        let seed = Seed::from_json(&seed.to_string()).expect("the seed is valid");
        Self {
            home: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
            multica: Emulator::start(seed).expect("the emulator starts"),
        }
    }

    fn file(&self) -> std::path::PathBuf {
        self.home.path().join(".fogon/factory.yaml")
    }

    fn requests(&self) -> usize {
        self.multica.log()["requests"].as_array().unwrap().len()
    }

    fn stored(&self) -> Vec<String> {
        std::fs::read_dir(self.keychain.path())
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("entry-"))
            .map(|entry| std::fs::read_to_string(entry.path()).unwrap())
            .collect()
    }

    /// `fogon init` with the flags of a non-interactive run, then `extra`.
    fn init(&self, stdin: &str, extra: &[&str], env: &[(&str, &str)]) -> Run {
        let mut args = vec![
            "init",
            "--url",
            self.multica.url(),
            "--workspace",
            "acme",
            "--machine",
            "m1",
            "--no-input",
        ];
        args.extend_from_slice(extra);
        self.run(&args, stdin, env)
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
            .env_remove("CI")
            .env_remove("DO_NOT_TRACK")
            .env_remove("FOGON_TELEMETRY")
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
}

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

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn position(text: &str, needle: &str) -> usize {
    text.find(needle)
        .expect("every step of the onboarding is printed")
}

#[test]
fn the_non_interactive_onboarding_goes_from_an_empty_home_to_a_passing_doctor() {
    let setup = Setup::new();
    let run = setup.init(
        &format!("{TOKEN}\n"),
        &["--token-stdin", "--telemetry", "no", "--yes"],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    let steps = [
        "2. Orchestrator and token",
        "Token stored in the test keychain.",
        "3. factory.yaml: the default brigade",
        "5. Usage data",
        "6. Plan",
        "  create   ",
        "7. Doctor",
        "credentials: token from the test keychain",
        "Next: fogon sync\n",
    ];
    let positions: Vec<usize> = steps.iter().map(|s| position(&run.stdout, s)).collect();
    assert!(positions.is_sorted(), "{}", run.stdout);
    assert!(run.stdout.contains("ok   Multica 0.11.2"), "{}", run.stdout);
    let file = setup.file();
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(file.parent().unwrap()), 0o700);
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(!text.contains("token:"), "{text}");
    assert!(text.contains("telemetry: false"), "{text}");
    // 1 runtime + one agent per role.
    assert_eq!(text.matches("  - name: ").count(), 1 + 4, "{text}");
    // D91: the v1 brigade is the Chief of Staff, the Developer, QA and the CI gate.
    for role in ["architect", "ciso", "devops"] {
        assert!(!text.contains(&format!("role: \"{role}\"")), "{text}");
    }
    // AC21: the QA is an agent of the brigade, and it is in every project's team (D53).
    assert!(
        text.contains("  - name: \"qa\"\n    role: \"qa\"\n"),
        "{text}"
    );
    assert!(
        text.contains("  - name: \"ci-gate\"\n    role: \"ci-gate\"\n"),
        "{text}"
    );
    assert_eq!(setup.stored(), [TOKEN]);
    // Written by init, loaded by every other command.
    let again = setup.run(&["doctor"], "", &[]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
}

#[test]
fn without_yes_the_plan_is_printed_and_nothing_is_written() {
    let setup = Setup::new();
    let run = setup.init(
        &format!("{TOKEN}\n"),
        &["--token-stdin", "--telemetry", "yes"],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(run.stdout.contains("  create   "), "{}", run.stdout);
    assert!(
        run.stdout.contains("nothing written: pass --yes to write"),
        "{}",
        run.stdout
    );
    assert!(!setup.file().exists());
}

#[test]
fn an_existing_file_is_kept_unless_replace_is_given() {
    let setup = Setup::new();
    let first = setup.init(
        &format!("{TOKEN}\n"),
        &["--token-stdin", "--telemetry", "no", "--yes"],
        &[],
    );
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let before = std::fs::read(setup.file()).unwrap();

    let kept = setup.init("", &["--telemetry", "yes", "--yes"], &[]);
    assert_eq!(kept.code, Some(0), "{}\n{}", kept.stdout, kept.stderr);
    assert!(kept.stdout.contains("  keep     "), "{}", kept.stdout);
    assert!(kept.stdout.contains("7. Doctor"), "{}", kept.stdout);
    assert_eq!(std::fs::read(setup.file()).unwrap(), before);

    let replaced = setup.init(
        "",
        &[
            "--telemetry",
            "yes",
            "--yes",
            "--replace",
            "--runtime",
            "box",
        ],
        &[],
    );
    assert_eq!(
        replaced.code,
        Some(0),
        "{}\n{}",
        replaced.stdout,
        replaced.stderr
    );
    assert!(
        replaced.stdout.contains("  replace  "),
        "{}",
        replaced.stdout
    );
    let backups: Vec<_> = std::fs::read_dir(setup.file().parent().unwrap())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .starts_with("factory.yaml.bak.")
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read(backups[0].path()).unwrap(), before);
    let text = std::fs::read_to_string(setup.file()).unwrap();
    assert!(
        text.contains("telemetry: true") && text.contains("\"box\""),
        "{text}"
    );
}

#[test]
fn a_missing_telemetry_answer_is_a_usage_error_unless_an_opt_out_applies() {
    let setup = Setup::new();
    let run = setup.init(&format!("{TOKEN}\n"), &["--token-stdin", "--yes"], &[]);
    assert_eq!(run.code, Some(2), "{}", run.stdout);
    assert!(run.stderr.contains("--telemetry"), "{}", run.stderr);
    assert!(!setup.file().exists());
    assert_eq!(setup.requests(), 0);
    assert_eq!(setup.stored(), Vec::<String>::new());

    for (name, value) in [("CI", "1"), ("DO_NOT_TRACK", "1"), ("FOGON_TELEMETRY", "0")] {
        let setup = Setup::new();
        let run = setup.init(
            &format!("{TOKEN}\n"),
            &["--token-stdin", "--yes"],
            &[(name, value)],
        );
        assert_eq!(run.code, Some(0), "{name}: {}\n{}", run.stdout, run.stderr);
        let text = std::fs::read_to_string(setup.file()).unwrap();
        assert!(text.contains("telemetry: false"), "{name}: {text}");
    }
}

#[test]
fn a_stored_token_is_reused_without_reading_stdin() {
    let setup = Setup::new();
    let login = setup.run(
        &[
            "login",
            "--url",
            setup.multica.url(),
            "--workspace",
            "acme",
            "--token-stdin",
            "--no-input",
        ],
        &format!("{TOKEN}\n"),
        &[],
    );
    assert_eq!(login.code, Some(0), "{}", login.stderr);
    let run = setup.init("", &["--telemetry", "no", "--yes"], &[]);
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("token already stored in the test keychain"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_rejected_token_stops_init_before_anything_is_written() {
    let setup = Setup::new();
    let run = setup.init(
        &format!("{OTHER_TOKEN}\n"),
        &["--token-stdin", "--telemetry", "no", "--yes"],
        &[],
    );
    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert!(
        run.stderr.contains("rejected the credentials"),
        "{}",
        run.stderr
    );
    assert!(!setup.file().exists());
    assert_eq!(setup.stored(), Vec::<String>::new());
}

#[test]
fn config_names_where_the_file_goes_and_the_next_step_says_so() {
    let setup = Setup::new();
    let target = setup.home.path().join("elsewhere.yaml");
    let target = target.to_str().unwrap();
    let run = setup.init(
        &format!("{TOKEN}\n"),
        &[
            "--token-stdin",
            "--telemetry",
            "no",
            "--yes",
            "--config",
            target,
        ],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    assert!(Path::new(target).exists());
    assert!(!setup.file().exists());
    assert!(
        run.stdout
            .ends_with(&format!("Next: fogon sync --config {target}\n")),
        "{}",
        run.stdout
    );
}

#[test]
fn a_bad_runtime_name_is_a_usage_error_and_writes_nothing() {
    let setup = Setup::new();
    let run = setup.init(
        &format!("{TOKEN}\n"),
        &[
            "--token-stdin",
            "--telemetry",
            "no",
            "--yes",
            "--runtime",
            "No Good!",
        ],
        &[],
    );
    assert_eq!(run.code, Some(2), "{}\n{}", run.stdout, run.stderr);
    assert!(!setup.file().exists());
}

#[test]
fn without_a_machine_and_without_a_terminal_init_names_the_flag() {
    let setup = Setup::new();
    let run = setup.run(
        &[
            "init",
            "--url",
            setup.multica.url(),
            "--workspace",
            "acme",
            "--token-stdin",
            "--no-input",
            "--telemetry",
            "no",
            "--yes",
        ],
        &format!("{TOKEN}\n"),
        &[],
    );
    assert_eq!(run.code, Some(2), "{}\n{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("   Machine:"), "{}", run.stdout);
    assert!(!run.stdout.contains("4. Machine"), "{}", run.stdout);
    assert!(run.stderr.contains("--machine"), "{}", run.stderr);
    assert!(run.stderr.contains("m1"), "{}", run.stderr);
    assert!(!setup.file().exists());
}

/// A git clone whose `origin` is `url`; with `.fogon/` when `home`.
fn clone_of(url: Option<&str>, home: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut commands = vec![vec!["init", "-q"]];
    if let Some(url) = url {
        commands.push(vec!["remote", "add", "origin", url]);
    }
    for args in commands {
        let status = Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(args)
            .status()
            .unwrap();
        assert!(status.success());
    }
    if home {
        std::fs::create_dir(dir.path().join(".fogon")).unwrap();
    }
    dir
}

const MEMORY: &str = "https://github.com/acme/memory";
/// A distinctive value for the agent CLI's login variable and for a credential in an origin URL.
const CLAUDE_TOKEN: &str = "sk-dummy-DISTINCTIVE-claude-login";
const ORIGIN_SECRET: &str = "ghp_dummyDISTINCTIVEoriginSecret";

#[test]
fn a_local_clone_becomes_a_home_project_with_the_whole_brigade() {
    let setup = Setup::new();
    let clone = clone_of(Some("https://github.com/acme/Web.git"), true);
    let path = clone.path().to_str().unwrap();
    let run = setup.init(
        &format!("{TOKEN}\n"),
        &[
            "--token-stdin",
            "--telemetry",
            "no",
            "--yes",
            "--project",
            path,
            "--memory-repo",
            MEMORY,
        ],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    let steps = [
        "1. Agent CLIs",
        "2. Orch",
        "4. Projects",
        "  project web (",
        "6. Plan",
    ];
    let positions: Vec<usize> = steps.iter().map(|s| position(&run.stdout, s)).collect();
    assert!(positions.is_sorted(), "{}", run.stdout);
    assert!(
        run.stdout.contains("4 agents; 1 project)"),
        "{}",
        run.stdout
    );
    let text = std::fs::read_to_string(setup.file()).unwrap();
    assert!(text.contains("home: true"), "{text}");
    assert!(text.contains(MEMORY), "{text}");
    for role in ["chief-of-staff", "developer", "qa", "ci-gate"] {
        assert!(text.matches(&format!("\"{role}\"")).count() >= 2, "{text}");
    }
    let again = setup.run(&["doctor"], "", &[]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
}

#[test]
fn ssh_origins_are_added_as_https_projects_and_the_doctor_passes() {
    let setup = Setup::new();
    let scp = clone_of(Some("git@github.com:acme/Web.git"), true);
    let url_form = clone_of(Some("ssh://git@github.com:22/acme/api.git"), true);
    let run = setup.init(
        &format!("{TOKEN}\n"),
        &[
            "--token-stdin",
            "--telemetry",
            "no",
            "--yes",
            "--project",
            scp.path().to_str().unwrap(),
            "--project",
            url_form.path().to_str().unwrap(),
        ],
        &[],
    );
    assert_eq!(run.code, Some(0), "{}\n{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("  project web (https://github.com/acme/Web)"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains("  project api (https://github.com/acme/api)"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("ok   orchestrator connection"));
    let text = std::fs::read_to_string(setup.file()).unwrap();
    assert!(!text.contains("git@"), "{text}");
    let again = setup.run(&["doctor"], "", &[]);
    assert_eq!(again.code, Some(0), "{}", again.stderr);
}

#[test]
fn a_project_that_cannot_be_added_stops_with_a_usage_error_and_writes_nothing() {
    let setup = Setup::new();
    let plain = tempfile::tempdir().unwrap();
    let no_origin = clone_of(None, true);
    let bad_url = clone_of(Some("http://github.com/acme/web"), true);
    let with_secret = clone_of(
        Some(&format!("https://{ORIGIN_SECRET}@github.com/acme/web")),
        true,
    );
    let no_home = clone_of(Some("https://github.com/acme/web"), false);
    let first = clone_of(Some("https://github.com/acme/web"), true);
    let second = clone_of(Some("https://github.com/other/Web.git"), true);
    let sub = first.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    let cases: Vec<(Vec<&Path>, &str)> = vec![
        (vec![plain.path()], "is not the root of a git work tree"),
        (vec![sub.as_path()], "is not the root of a git work tree"),
        (vec![no_origin.path()], "has no origin remote"),
        (vec![bad_url.path()], "only https:// URLs are allowed"),
        (vec![with_secret.path()], "must not have user info"),
        (
            vec![no_home.path()],
            "has no .fogon/: run 'fogon init project --path",
        ),
        (vec![first.path(), second.path()], "already taken"),
    ];
    for (paths, message) in cases {
        let mut args = vec!["--token-stdin", "--telemetry", "no", "--yes"];
        for path in &paths {
            args.push("--project");
            args.push(path.to_str().unwrap());
        }
        let run = setup.init(&format!("{TOKEN}\n"), &args, &[]);
        assert_eq!(run.code, Some(2), "{message}: {}", run.stderr);
        assert!(run.stderr.contains(message), "{message}: {}", run.stderr);
        assert!(!run.stderr.contains(ORIGIN_SECRET), "{}", run.stderr);
        assert!(!run.stdout.contains(ORIGIN_SECRET), "{}", run.stdout);
        assert!(!setup.file().exists());
        assert!(setup.stored().is_empty(), "the token was stored");
        assert_eq!(setup.requests(), 0, "{message}");
    }
}

#[test]
fn the_agent_clis_are_reported_by_file_existence_and_never_run() {
    let setup = Setup::new();
    let bin = tempfile::tempdir().unwrap();
    let marker = bin.path().join("ran");
    let stub = |name: &str| {
        let path = bin.path().join(name);
        std::fs::write(&path, format!("#!/bin/sh\ntouch {}\n", marker.display())).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    let path_env = bin.path().to_str().unwrap().to_owned();
    let env = [("PATH", path_env.as_str()), ("CLAUDE_CODE_OAUTH_TOKEN", "")];
    let flags = [
        "--token-stdin",
        "--telemetry",
        "no",
        "--yes",
        "--skip-doctor",
    ];
    let stdin = format!("{TOKEN}\n");

    let none = setup.init(&stdin, &flags, &env);
    assert_eq!(none.code, Some(0), "{}\n{}", none.stdout, none.stderr);
    assert!(none.stdout.contains("claude: not found"), "{}", none.stdout);
    assert!(none.stdout.contains("codex: not found"), "{}", none.stdout);

    stub("claude");
    stub("codex");
    let found = setup.init(&stdin, &flags, &env);
    assert!(
        found.stdout.contains("claude: found, not logged in")
            || found.stdout.contains("claude: found, login unknown"),
        "{}",
        found.stdout
    );
    assert!(
        found.stdout.contains("codex: found, not logged in"),
        "{}",
        found.stdout
    );

    std::fs::create_dir_all(setup.home.path().join(".codex")).unwrap();
    std::fs::write(setup.home.path().join(".codex/auth.json"), "{}").unwrap();
    let logged = setup.init(
        &stdin,
        &flags,
        &[
            ("PATH", path_env.as_str()),
            ("CLAUDE_CODE_OAUTH_TOKEN", CLAUDE_TOKEN),
        ],
    );
    assert_eq!(logged.code, Some(0), "{}\n{}", logged.stdout, logged.stderr);
    assert!(!logged.stdout.contains(CLAUDE_TOKEN));
    assert!(!logged.stderr.contains(CLAUDE_TOKEN));
    assert!(!found_in(setup.home.path(), CLAUDE_TOKEN));
    assert!(
        logged.stdout.contains("claude: found, logged in"),
        "{}",
        logged.stdout
    );
    assert!(
        logged.stdout.contains("codex: found, logged in"),
        "{}",
        logged.stdout
    );
    assert!(!marker.exists(), "an agent CLI was run");
}
