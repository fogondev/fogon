//! `fogon doctor --host`: the real binary, the Multica emulator and the provider emulator posing as
//! `claude` (D48, FOGO-54 AC 17-19, 22-24, 27). Never a real Multica, never a real `claude`.

#![allow(clippy::expect_used, clippy::unwrap_used)] // test code may panic

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

use fogon_multica_emulator::{Emulator, Seed};
use serde_json::{Value, json};

const TOKEN: &str = "mul_s3cr3t_t0k3n";
const WORKSPACE: &str = "fogondev";
const DAEMON: &str = "00000000-0000-4000-8000-0000000000d1";
const FAKE_OAUTH: &str = "fake-token-for-test";
const EMAIL: &str = "agent@example.invalid";
const SKIPPED: &str = "host checks: skipped (run 'fogon doctor --host <runtime>' on the runtime's machine as the agents' user)";
/// The projects of the factory: one agent, and one station, each.
const STATIONS: [&str; 3] = ["kitchen", "bakery", "pantry"];

/// `pantry` is not logged in, `bakery` has a login of its own, `kitchen` only the environment's.
const MIXED: &str = r#"{"version": 1, "rules": [
  {"args": ["--version"], "stdout": "2.1.337 (Claude Code)\n", "exit": 0},
  {"args": ["auth", "status"], "env": {"CLAUDE_CONFIG_DIR": {"suffix": "/stations/pantry/claude"}},
   "stdout": "{\"loggedIn\": false, \"authMethod\": \"none\", \"email\": \"agent@example.invalid\"}\n", "exit": 1},
  {"args": ["auth", "status"], "env": {"CLAUDE_CODE_OAUTH_TOKEN": {"unset": true},
   "CLAUDE_CONFIG_DIR": {"suffix": "/stations/bakery/claude"}},
   "stdout": "{\"loggedIn\": true, \"authMethod\": \"claude.ai\", \"email\": \"agent@example.invalid\"}\n", "exit": 0},
  {"args": ["auth", "status"], "env": {"CLAUDE_CODE_OAUTH_TOKEN": {"unset": true}},
   "stdout": "{\"loggedIn\": false, \"authMethod\": \"none\", \"email\": \"agent@example.invalid\"}\n", "exit": 1},
  {"args": ["auth", "status"],
   "stdout": "{\"loggedIn\": true, \"authMethod\": \"oauth_token\", \"email\": \"agent@example.invalid\"}\n", "exit": 0}
]}"#;

fn emulator() -> PathBuf {
    let exe = std::env::current_exe().expect("test executable");
    exe.ancestors()
        .map(|dir| dir.join("fogon-provider-emulator"))
        .find(|bin| bin.is_file())
        .expect(
            "fogon-provider-emulator is not built: run `cargo build -p fogon-provider-emulator`",
        )
}

fn example(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../fogon-provider-emulator/examples")
        .join(name)
}

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

struct World {
    multica: Emulator,
    dir: tempfile::TempDir,
    /// `claude` and its script live here, first in the PATH of the binary.
    bin: tempfile::TempDir,
    /// The Fogón directory, with a config dir per project agent.
    fogon_dir: tempfile::TempDir,
    /// The test keychain (dummy entries only); `calls.log` says what was asked of it.
    keychain: tempfile::TempDir,
}

impl World {
    fn new(script: &Path) -> Self {
        let seed = json!({
            "token": TOKEN,
            "workspace": {"id": "00000000-0000-4000-8000-000000000001", "name": "Fogón dev", "slug": WORKSPACE, "role": "owner", "repos": []},
            "statuses": [{"key": "todo"}, {"key": "done"}, {"key": "cancelled"}],
            "runtimes": [{
                "id": "00000000-0000-4000-8000-0000000000a1", "daemon_id": DAEMON,
                "name": "Claude (m1)", "custom_name": null, "provider": "claude",
                "runtime_mode": "local", "status": "online"
            }]
        });
        let world = Self {
            multica: Emulator::start(Seed::from_json(&seed.to_string()).unwrap()).unwrap(),
            dir: tempfile::tempdir().unwrap(),
            bin: tempfile::tempdir().unwrap(),
            fogon_dir: tempfile::tempdir().unwrap(),
            keychain: tempfile::tempdir().unwrap(),
        };
        let mut projects = String::new();
        for station in STATIONS {
            writeln!(
                projects,
                "  - name: {station}\n    repos:\n      - url: https://github.com/acme/{station}\n        home: true\n    agent_profile: frontier"
            )
            .unwrap();
        }
        std::fs::write(
            world.dir.path().join("factory.yaml"),
            format!(
                "orchestrator:\n  type: multica\n  url: ${{MULTICA_URL}}\n  token: ${{MULTICA_API_TOKEN}}\n  workspace: ${{MULTICA_WORKSPACE}}\nproviders:\n  - claude-code\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n    runtime: local\nprojects:\n{projects}"
            ),
        )
        .unwrap();
        world.install_claude(script);
        for station in STATIONS {
            std::fs::create_dir_all(
                world
                    .fogon_dir
                    .path()
                    .join("stations")
                    .join(station)
                    .join("claude"),
            )
            .unwrap();
        }
        let adopt = world.fogon(&["adopt", "runtime", "local", DAEMON], &[]);
        assert_eq!(adopt.code, Some(0), "{}", adopt.stderr);
        world
    }

    /// A `claude` that answers like `script` and logs every call to `log.jsonl`.
    fn install_claude(&self, script: &Path) {
        let mut body: Value =
            serde_json::from_str(&std::fs::read_to_string(script).unwrap()).unwrap();
        body["log"] = json!(self.log().to_str().unwrap());
        std::fs::write(
            self.bin.path().join("fogon-provider-emulator.json"),
            body.to_string(),
        )
        .unwrap();
        let link = self.bin.path().join("claude");
        if !link.exists() {
            std::os::unix::fs::symlink(emulator(), link).unwrap();
        }
    }

    fn log(&self) -> PathBuf {
        self.bin.path().join("log.jsonl")
    }

    fn invocations(&self) -> Vec<Value> {
        std::fs::read_to_string(self.log())
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }

    fn requests(&self) -> Vec<String> {
        self.multica.log()["requests"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| {
                format!(
                    "{} {}",
                    r["method"].as_str().unwrap(),
                    r["path"].as_str().unwrap()
                )
            })
            .collect()
    }

    fn fogon(&self, args: &[&str], envs: &[(&str, &str)]) -> Run {
        self.fogon_without(args, envs, &[])
    }

    /// Like `fogon`, with these variables removed from the environment.
    fn fogon_without(&self, args: &[&str], envs: &[(&str, &str)], unset: &[&str]) -> Run {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        command
            .env("FOGON_DOCKER", "/nonexistent/docker")
            .current_dir(self.dir.path())
            .env("FOGON_TEST_CREDENTIAL_STORE", self.keychain.path())
            .env_remove("FOGON_TEST_CREDENTIAL_STORE_FAIL")
            .args(args)
            .args([
                "--config",
                self.dir.path().join("factory.yaml").to_str().unwrap(),
            ])
            .args([
                "--state",
                self.dir.path().join("state.db").to_str().unwrap(),
            ])
            .env_remove("CLAUDE_CODE_OAUTH_TOKEN")
            .env("PATH", self.bin.path())
            .env("MULTICA_URL", self.multica.url())
            .env("MULTICA_API_TOKEN", TOKEN)
            .env("MULTICA_WORKSPACE", WORKSPACE)
            .envs(envs.iter().copied());
        for name in unset {
            command.env_remove(name);
        }
        let output = command.output().expect("the binary runs");
        let run = Run {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        };
        for secret in [TOKEN, FAKE_OAUTH, EMAIL] {
            assert!(
                !run.stdout.contains(secret) && !run.stderr.contains(secret),
                "{secret} was printed: {}{}",
                run.stdout,
                run.stderr
            );
        }
        run
    }

    fn doctor(&self, host: &[&str], envs: &[(&str, &str)]) -> Run {
        let mut args = vec!["doctor"];
        args.extend_from_slice(host);
        self.fogon(&args, envs)
    }

    fn host(&self, envs: &[(&str, &str)]) -> Run {
        let dir = self.fogon_dir.path().to_str().unwrap().to_owned();
        self.doctor(&["--host", "local", "--dir", &dir], envs)
    }
}

fn host_lines(run: &Run) -> Vec<&str> {
    run.stdout
        .lines()
        .filter(|l| l.starts_with("ok   host") || l.starts_with("FAIL host"))
        .collect()
}

#[test]
fn agents_that_share_the_environment_token_pass_and_say_so() {
    let world = World::new(&example("claude-brigade.json"));
    let run = world.host(&[("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH)]);

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    let lines = host_lines(&run);
    assert_eq!(lines.len(), 5, "{lines:?}");
    assert_eq!(lines[0], "ok   host claude-code CLI: 2.1.337 (Claude Code)");
    // Each project agent's login is checked.
    for (line, station) in lines[1..4].iter().zip(STATIONS) {
        assert_eq!(
            *line,
            format!(
                "ok   host login {station} (claude-code): logged in (oauth_token), from the environment; its config dir alone is not logged in"
            )
        );
    }
    assert!(lines[4].starts_with(
        "ok   host logins (claude-code): all 3 agents log in with the same credential"
    ));
    assert!(!run.stdout.contains(SKIPPED));

    // AC 20: one --version, then per agent probe 1 (token inherited) and probe 2 (cleared).
    let log = world.invocations();
    assert_eq!(log.len(), 7, "{log:?}");
    assert_eq!(log[0]["args"], json!(["--version"]));
    for (i, station) in STATIONS.iter().enumerate() {
        let dir = world
            .fogon_dir
            .path()
            .join("stations")
            .join(station)
            .join("claude");
        assert_eq!(log[1 + 2 * i]["args"], json!(["auth", "status"]));
        assert_eq!(log[1 + 2 * i]["config_dir"], dir.to_str().unwrap());
        assert_eq!(log[1 + 2 * i]["oauth_token_set"], true);
        assert_eq!(log[2 + 2 * i]["config_dir"], dir.to_str().unwrap());
        assert_eq!(log[2 + 2 * i]["oauth_token_set"], false);
    }
}

#[test]
fn without_the_token_every_agent_is_not_logged_in() {
    let world = World::new(&example("claude-brigade.json"));
    let run = world.host(&[]);

    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    let lines = host_lines(&run);
    assert_eq!(lines.len(), 4, "{lines:?}");
    for (line, station) in lines[1..].iter().zip(STATIONS) {
        assert_eq!(
            *line,
            format!("FAIL host login {station} (claude-code): not logged in (none)")
        );
    }
    assert!(!run.stdout.contains("host logins"));
    // No second probe for an agent that is not logged in.
    assert_eq!(world.invocations().len(), 1 + 3);
}

#[test]
fn an_agent_with_its_own_login_and_an_agent_that_is_not_logged_in_are_told_apart() {
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("mixed.json");
    std::fs::write(&script, MIXED).unwrap();
    let world = World::new(&script);
    let run = world.host(&[("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH)]);

    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    let text = &run.stdout;
    assert!(
        text.contains(
            "ok   host login bakery (claude-code): logged in (oauth_token), its config dir alone is logged in too"
        ),
        "{text}"
    );
    assert!(text.contains("FAIL host login pantry (claude-code): not logged in (none)"));
    assert!(text.contains(
        "ok   host login kitchen (claude-code): logged in (oauth_token), from the environment"
    ));
    assert!(!text.contains("host logins"));
}

#[test]
fn the_multica_token_is_not_handed_to_the_provider_cli() {
    // A rule that only answers when Fogón's own variables are absent; anything else is garbage.
    let dir = tempfile::tempdir().unwrap();
    let script = dir.path().join("canary.json");
    std::fs::write(
        &script,
        json!({"version": 1, "rules": [
            {"args": ["--version"], "stdout": "2.1.337 (Claude Code)\n", "exit": 0},
            {"args": ["auth", "status"],
             "env": {"MULTICA_API_TOKEN": {"unset": true}, "MULTICA_URL": {"unset": true},
                     "MULTICA_WORKSPACE": {"unset": true}},
             "stdout": "{\"loggedIn\": true, \"authMethod\": \"oauth_token\"}\n", "exit": 0},
            {"args": ["auth", "status"], "stdout": "leaked\n", "exit": 3}
        ]})
        .to_string(),
    )
    .unwrap();
    let world = World::new(&script);
    let run = world.host(&[]);

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
}

#[test]
fn a_missing_cli_is_one_line_and_no_login_is_probed() {
    let world = World::new(&example("claude-brigade.json"));
    let empty = tempfile::tempdir().unwrap();
    let dir = world.fogon_dir.path().to_str().unwrap().to_owned();
    let args = ["doctor", "--host", "local", "--dir", &dir];
    let run = world.fogon(&args, &[("PATH", empty.path().to_str().unwrap())]);

    assert_eq!(run.code, Some(1));
    assert_eq!(
        host_lines(&run),
        ["FAIL host claude-code CLI: not installed (claude not found in PATH)"]
    );
    assert_eq!(world.invocations(), Vec::<Value>::new());
}

#[test]
fn an_unknown_host_is_a_usage_error_before_any_request_or_process() {
    let world = World::new(&example("claude-brigade.json"));
    let before = world.requests().len();
    let run = world.doctor(&["--host", "nope"], &[]);

    assert_eq!(run.code, Some(2), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stderr
            .contains("--host \"nope\" is not a runtime of type host")
    );
    assert_eq!(run.stdout, "");
    assert_eq!(world.requests().len(), before, "no request was sent");
    assert_eq!(world.invocations(), Vec::<Value>::new());
}

#[test]
fn dir_without_host_and_home_unset_without_dir_are_usage_errors() {
    let world = World::new(&example("claude-brigade.json"));
    let run = world.doctor(&["--dir", "/x"], &[]);
    assert_eq!(run.code, Some(2));

    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .env("FOGON_DOCKER", "/nonexistent/docker")
        .current_dir(world.dir.path())
        .args(["doctor", "--host", "local", "--config"])
        .arg(world.dir.path().join("factory.yaml"))
        .env_remove("HOME")
        .env("MULTICA_URL", world.multica.url())
        .env("MULTICA_API_TOKEN", TOKEN)
        .env("MULTICA_WORKSPACE", WORKSPACE)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("--dir is required when HOME is not set")
    );
    assert_eq!(world.invocations(), Vec::<Value>::new());
}

#[test]
fn host_checks_still_run_when_the_orchestrator_is_down() {
    let world = World::new(&example("claude-brigade.json"));
    let run = world.host(&[
        ("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH),
        ("MULTICA_API_TOKEN", "wrong-token"),
    ]);

    assert_eq!(run.code, Some(1));
    assert!(run.stdout.contains("FAIL orchestrator connection"));
    assert!(!run.stdout.contains("runtime local"));
    assert_eq!(host_lines(&run).len(), 5);
}

const ORCHESTRATOR_VARIABLES: [&str; 3] = ["MULTICA_URL", "MULTICA_API_TOKEN", "MULTICA_WORKSPACE"];

impl World {
    fn keychain_calls(&self) -> String {
        std::fs::read_to_string(self.keychain.path().join("calls.log"))
            .unwrap_or_default()
            .lines()
            // The doctor also reads the eval token, a different entry: not what these tests watch.
            .filter(|line| !line.ends_with("dev.fogon.eval"))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The file with its token line removed and the URL and workspace written out.
    fn use_the_keychain_for_the_token(&self) {
        let path = self.dir.path().join("factory.yaml");
        let text = std::fs::read_to_string(&path)
            .unwrap()
            .replace("  token: ${MULTICA_API_TOKEN}\n", "")
            .replace("${MULTICA_URL}", self.multica.url())
            .replace("${MULTICA_WORKSPACE}", WORKSPACE);
        std::fs::write(path, text).unwrap();
    }

    fn host_without(&self, envs: &[(&str, &str)], unset: &[&str]) -> Run {
        let dir = self.fogon_dir.path().to_str().unwrap().to_owned();
        let args = ["doctor", "--host", "local", "--dir", &dir];
        self.fogon_without(&args, envs, unset)
    }
}

#[test]
fn without_the_orchestrator_variables_the_host_checks_run_and_nothing_is_sent() {
    let world = World::new(&example("claude-brigade.json"));
    let requests = world.requests().len();
    let calls = world.keychain_calls();
    let run = world.host_without(
        &[("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH)],
        &ORCHESTRATOR_VARIABLES,
    );

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains(
        "skip orchestrator connection: MULTICA_URL, MULTICA_API_TOKEN, MULTICA_WORKSPACE are not set (not needed for the host checks)"
    ), "{}", run.stdout);
    assert_eq!(host_lines(&run).len(), 5, "{}", run.stdout);
    assert!(
        !run.stdout.lines().any(|l| l.starts_with("orchestrator:")),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("credentials:") && !run.stdout.contains("runtime local"));
    assert_eq!(world.requests().len(), requests, "no request was sent");
    assert_eq!(world.keychain_calls(), calls, "the keychain was not read");
}

#[test]
fn one_unset_variable_is_named_in_the_singular() {
    let world = World::new(&example("claude-brigade.json"));
    let run = world.host_without(
        &[("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH)],
        &["MULTICA_API_TOKEN"],
    );
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains(
        "skip orchestrator connection: MULTICA_API_TOKEN is not set (not needed for the host checks)"
    ));
}

#[test]
fn without_a_token_line_and_an_empty_keychain_the_orchestrator_is_skipped() {
    let world = World::new(&example("claude-brigade.json"));
    world.use_the_keychain_for_the_token();
    let requests = world.requests().len();
    let run = world.host_without(
        &[("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH)],
        &ORCHESTRATOR_VARIABLES,
    );

    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("skip orchestrator connection: no Multica token for "),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout
            .contains(" for this user (not needed for the host checks)")
    );
    assert!(world.keychain_calls().contains("get"));
    assert_eq!(world.requests().len(), requests, "no request was sent");
    assert_eq!(host_lines(&run).len(), 5);

    // The keychain that cannot be read is told apart.
    let run = world.host_without(
        &[
            ("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH),
            ("FOGON_TEST_CREDENTIAL_STORE_FAIL", "unavailable"),
        ],
        &ORCHESTRATOR_VARIABLES,
    );
    assert_eq!(run.code, Some(0), "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout
            .contains("skip orchestrator connection: cannot read the token from the test keychain"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("(not needed for the host checks)"));
}

#[test]
fn any_other_problem_of_the_file_still_fails_and_no_host_check_runs() {
    let world = World::new(&example("claude-brigade.json"));
    let path = world.dir.path().join("factory.yaml");
    let text = std::fs::read_to_string(&path).unwrap().replace(
        "  - claude-code\nruntimes",
        "  - claude-code\n  - nope\nruntimes",
    );
    std::fs::write(&path, text).unwrap();
    let run = world.host_without(
        &[("CLAUDE_CODE_OAUTH_TOKEN", FAKE_OAUTH)],
        &ORCHESTRATOR_VARIABLES,
    );

    assert_eq!(run.code, Some(1), "{}{}", run.stdout, run.stderr);
    assert!(run.stderr.contains("error: "), "{}", run.stderr);
    assert_eq!(host_lines(&run), Vec::<&str>::new());
    assert_eq!(world.invocations(), Vec::<Value>::new());
}
