//! `fogon eval run` as a user runs it (FOGO-84): a scripted `docker`, a directory keychain and, for
//! the confirmation, a pseudo-terminal from `script(1)`. No engine, no provider, no tokens.
//!
//! The binary refuses to run as the brigade's own OS account (`fogon`), as the product must; the
//! tests give it a stand-in `id` first on `PATH`, which changes nothing else.
#![cfg(all(unix, feature = "test-credential-store"))]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};

const IMAGE_ID: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const TOKEN: &str = "sk-ant-oat01-KEYCHAINVALUE";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn script(path: &Path, body: &str) {
    std::fs::write(path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).unwrap();
}

/// Everything one test needs: a scripted `docker` and `id`, a keychain, a home directory.
struct World {
    dir: tempfile::TempDir,
    candidate: PathBuf,
}

/// The emulator next to `fogon`; built on demand when only this package was built.
fn ensure_emulator() {
    let fogon = Path::new(env!("CARGO_BIN_EXE_fogon"));
    if !fogon
        .parent()
        .unwrap()
        .join("fogon-agent-cli-emulator")
        .is_file()
    {
        let cargo = std::env::var("CARGO").unwrap_or_else(|_| "cargo".into());
        let built = Command::new(cargo)
            .args(["build", "-q", "-p", "fogon-agent-cli-emulator"])
            .current_dir(root())
            .status()
            .unwrap();
        assert!(built.success());
    }
}

impl World {
    fn new() -> Self {
        static BUILT: std::sync::Once = std::sync::Once::new();
        BUILT.call_once(ensure_emulator);
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for sub in ["bin", "keychain", "home", "state"] {
            std::fs::create_dir(p.join(sub)).unwrap();
        }
        script(
            &p.join("bin/id"),
            "case \"$1\" in -un) echo tester;; *) echo 501;; esac",
        );
        // The engine: answers the probes, records each call, and plays `run` from files.
        // The client's environment is cleared by the product: the script cannot read the test's.
        let state = p.join("state");
        script(
            &p.join("bin/docker"),
            &(format!("S='{}'\nFAKE_ID='{IMAGE_ID}'\n", state.display())
                + r#"echo "$@" >> "$S/calls"
case "$1" in
  version) echo 27.0.0 ;;
  context) case "$2" in show) echo default ;; *) echo unix:///fake ;; esac ;;
  image)
    [ -f "$S/no-image" ] && exit 1
    case "$4" in
      '{{.Id}}') echo "$FAKE_ID" ;;
      *) echo "$FAKE_ID $(cat "$S/version" 2>/dev/null)" ;;
    esac ;;
  ps) cat "$S/ps" 2>/dev/null ;;
  kill) echo "$2" >> "$S/killed" ;;
  run)
    n=$(ls "$S" | grep -c '^run-argv')
    printf '%s\n' "$@" > "$S/run-argv.$n"
    env > "$S/run-env.$n"
    echo $PPID > "$S/client-pid"
    cat "$S/stream"
    if [ -f "$S/block" ]; then
      while [ ! -f "$S/killed" ]; do sleep 0.05; done
      exit 137
    fi
    exit "$(cat "$S/exit" 2>/dev/null || echo 0)" ;;
esac"#),
        );
        std::fs::write(p.join("state/version"), "2.1.332").unwrap();
        std::fs::write(
            p.join("state/stream"),
            concat!(
                r#"{"type":"assistant","message":{"id":"msg_1","model":"claude-sonnet-5-5","usage":{"input_tokens":10,"output_tokens":5}}}"#,
                "\n",
                r#"{"type":"result","usage":{"input_tokens":10,"output_tokens":5}}"#,
                "\n",
            ),
        )
        .unwrap();
        // The eval token, as `fogon eval setup` stores it (the account is the hex of the name).
        let account = "claude-code".bytes().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        });
        std::fs::write(p.join(format!("keychain/entry-{account}")), TOKEN).unwrap();
        // A candidate pack that differs in the developer's role only.
        let candidate = p.join("candidate");
        copy(&root().join("roles"), &candidate);
        let role = candidate.join("developer/ROLE.md");
        let mut text = std::fs::read_to_string(&role).unwrap();
        text.push_str("\nOne more line.\n");
        std::fs::write(&role, text).unwrap();
        Self { dir, candidate }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
        for name in [
            "CLAUDECODE",
            "CLAUDE_CODE_ENTRYPOINT",
            "FOGON_AGENT_CLI_STATE",
        ] {
            command.env_remove(name);
        }
        for (name, _) in std::env::vars().filter(|(n, _)| n.starts_with("MULTICA_")) {
            command.env_remove(name);
        }
        let path = format!(
            "{}:{}",
            self.path("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        command
            .current_dir(root())
            .env("PATH", path)
            .env("HOME", self.path("home"))
            .env("FOGON_DOCKER", self.path("bin/docker"))
            .env("FAKE_STATE", self.path("state"))
            .env("FAKE_ID", IMAGE_ID)
            .env("FOGON_TEST_CREDENTIAL_STORE", self.path("keychain"))
            .args(["eval", "run", "--baseline", "roles", "--candidate"])
            .arg(&self.candidate)
            .args(["--case", "developer-small-feature"])
            // The eval cases are frozen (D92) against the pre-D91 workflow.
            .arg("--baseline-workflow")
            .arg(root().join("crates/fogon-cli/tests/fixtures/eval-brigade.json"))
            .arg("--candidate-workflow")
            .arg(root().join("crates/fogon-cli/tests/fixtures/eval-brigade.json"))
            .args(args)
            .stdin(Stdio::null());
        command
    }

    fn calls(&self) -> String {
        std::fs::read_to_string(self.path("state/calls")).unwrap_or_default()
    }

    fn ran(&self) -> usize {
        self.calls()
            .lines()
            .filter(|l| l.starts_with("run "))
            .count()
    }

    fn out_dir(&self) -> PathBuf {
        self.path("out")
    }

    /// Runs with the confirmation answered `answer` on a pseudo-terminal.
    fn answered(&self, answer: &str, extra: &[&str]) -> (Option<i32>, String) {
        let out = self.out_dir();
        let mut args = vec!["--out", out.to_str().unwrap()];
        args.extend(extra);
        let mut child = self.in_pty(&args);
        child.1.write_all(format!("{answer}\n").as_bytes()).unwrap();
        child.1.flush().unwrap();
        finish(child.0, child.2, Duration::from_secs(120))
    }

    /// Starts the command on a pseudo-terminal: the child, its stdin, and a thread reading its output.
    fn in_pty(
        &self,
        args: &[&str],
    ) -> (
        Child,
        std::process::ChildStdin,
        std::thread::JoinHandle<String>,
    ) {
        let command = self.command(args);
        let mut script = Command::new("script");
        if cfg!(target_os = "macos") {
            script.args(["-q", "/dev/null"]);
            script.arg(command.get_program());
            script.args(command.get_args());
        } else {
            let mut line = String::new();
            line.push_str(&shell_quote(command.get_program().to_str().unwrap()));
            for arg in command.get_args() {
                line.push(' ');
                line.push_str(&shell_quote(arg.to_str().unwrap()));
            }
            script.args(["-q", "-e", "-c", &line, "/dev/null"]);
        }
        script.current_dir(root());
        for (name, value) in command.get_envs() {
            match value {
                Some(value) => script.env(name, value),
                None => script.env_remove(name),
            };
        }
        let mut child = script
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let reader = std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = stdout.read_to_end(&mut bytes);
            let _ = stderr.read_to_end(&mut bytes);
            String::from_utf8_lossy(&bytes).into_owned()
        });
        (child, stdin, reader)
    }
}

fn shell_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

/// Waits for `child` (stdin kept open until it ends) and returns its exit code and output.
fn finish(
    mut child: Child,
    reader: std::thread::JoinHandle<String>,
    limit: Duration,
) -> (Option<i32>, String) {
    let started = Instant::now();
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            return (status.code(), reader.join().unwrap());
        }
        assert!(started.elapsed() < limit, "the command did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

fn text(output: &Output) -> (String, String) {
    (
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// Whether a pseudo-terminal can be made here: `script(1)` runs `true` on one. A sandbox that
/// forbids `openpty` skips the tests that need one.
fn have_script() -> bool {
    let mut script = Command::new("script");
    if cfg!(target_os = "macos") {
        script.args(["-q", "/dev/null", "true"]);
    } else {
        script.args(["-q", "-e", "-c", "true", "/dev/null"]);
    }
    script
        .stdin(Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn each_agent_marker_refuses_run_before_any_engine_call() {
    // AC 40
    let world = World::new();
    for marker in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "MULTICA_CLI_PATH",
        "MULTICA_TASK_ID",
        "FOGON_AGENT_CLI_STATE",
    ] {
        let output = world.command(&[]).env(marker, "1").output().unwrap();
        let (_, stderr) = text(&output);
        assert_eq!(output.status.code(), Some(2), "{marker}");
        assert!(
            stderr.contains("real runs cannot start inside an agent session"),
            "{stderr}"
        );
        assert_eq!(world.calls(), "", "{marker}: the engine was called");
    }
}

#[test]
fn a_missing_image_or_token_refuses_before_the_plan() {
    // AC 65
    let world = World::new();
    std::fs::write(world.path("state/no-image"), "").unwrap();
    let output = world.command(&[]).output().unwrap();
    let (stdout, stderr) = text(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains("run: fogon eval setup"), "{stderr}");
    assert!(!stdout.contains("plan:"));
    assert_eq!(world.ran(), 0);

    let world = World::new();
    for entry in std::fs::read_dir(world.path("keychain")).unwrap().flatten() {
        std::fs::remove_file(entry.path()).unwrap();
    }
    let output = world
        .command(&[])
        .env("CLAUDE_CODE_OAUTH_TOKEN", "caller-value")
        .output()
        .unwrap();
    let (stdout, stderr) = text(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr.contains("no eval token: run: fogon eval setup"),
        "{stderr}"
    );
    assert!(!stdout.contains("plan:"));
    assert_eq!(world.ran(), 0);
}

#[test]
fn an_old_or_unreadable_claude_code_version_refuses_before_the_plan() {
    // AC 55
    for old in ["2.1.331", "2.1.40", "", "latest"] {
        let world = World::new();
        std::fs::write(world.path("state/version"), old).unwrap();
        let output = world.command(&[]).output().unwrap();
        let (stdout, stderr) = text(&output);
        assert_eq!(output.status.code(), Some(2), "{old:?}");
        assert!(stderr.contains("2.1.332"), "{stderr}");
        assert!(stderr.contains("fogon eval setup --rebuild"), "{stderr}");
        let shown = if old.starts_with(|c: char| c.is_ascii_digit()) {
            old
        } else {
            "unknown"
        };
        assert!(
            stderr.contains(&format!("Claude Code {shown} ")),
            "{stderr}"
        );
        assert!(!stdout.contains("plan:"));
    }
    for fine in ["2.1.332", "2.2.0"] {
        let world = World::new();
        std::fs::write(world.path("state/version"), fine).unwrap();
        let output = world.command(&[]).output().unwrap();
        let (stdout, _) = text(&output);
        // Past the version: the plan is printed and, with no terminal, the run is refused.
        assert!(stdout.contains("plan:"), "{fine}: {stdout}");
        assert_eq!(world.ran(), 0);
    }
}

#[test]
fn without_a_terminal_it_refuses_and_runs_nothing() {
    // AC 34
    let world = World::new();
    let output = world.command(&[]).output().unwrap();
    let (_, stderr) = text(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr.contains("eval run needs an interactive terminal to confirm spending"),
        "{stderr}"
    );
    assert_eq!(world.ran(), 0);
}

#[test]
fn jobs_outside_1_to_8_are_refused_with_exit_2_and_nothing_runs() {
    let world = World::new();
    for jobs in ["0", "9", "x"] {
        let output = world.command(&["--jobs", jobs]).output().unwrap();
        let (_, stderr) = text(&output);
        assert_eq!(output.status.code(), Some(2), "{jobs}: {stderr}");
        assert!(stderr.contains("--jobs"), "{jobs}: {stderr}");
    }
    assert_eq!(world.ran(), 0);
}

#[test]
fn with_jobs_2_both_runs_happen_and_finish_as_with_one() {
    if !have_script() {
        return;
    }
    let world = World::new();
    let (code, output) = world.answered("y", &["--jobs", "2"]);
    assert_eq!(code, Some(0), "{output}");
    assert_eq!(world.ran(), 2, "{output}");
    assert!(output.contains("eval run: 2 runs"), "{output}");
    let first = output.find("baseline #1").unwrap();
    assert!(first < output.find("candidate #1").unwrap(), "{output}");
}

#[test]
fn a_leftover_container_is_listed_and_never_killed() {
    // AC 78, first part
    let world = World::new();
    std::fs::write(world.path("state/ps"), "fogon-eval-old-1\n").unwrap();
    let output = world.command(&[]).output().unwrap();
    let (stdout, _) = text(&output);
    assert!(
        stdout.contains(
            "leftover container fogon-eval-old-1: stop it with docker kill fogon-eval-old-1"
        ),
        "{stdout}"
    );
    assert!(!world.calls().lines().any(|l| l.starts_with("kill ")));
}

#[test]
fn a_used_out_directory_and_an_unreadable_reuse_record_are_refused() {
    // AC 84.2
    let world = World::new();
    std::fs::create_dir(world.out_dir()).unwrap();
    std::fs::write(world.out_dir().join("old.json"), "{}").unwrap();
    let out = world.out_dir();
    let output = world
        .command(&["--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains("already holds records"), "{stderr}");
    assert!(!stdout.contains("plan:"));

    let world = World::new();
    let reuse = world.path("reuse");
    std::fs::create_dir(&reuse).unwrap();
    std::fs::write(reuse.join("bad.json"), "not a record").unwrap();
    let output = world
        .command(&["--reuse", reuse.to_str().unwrap()])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr.contains("bad.json"), "{stderr}");
    assert!(!stdout.contains("plan:"));
}

#[test]
fn only_yes_runs_and_every_other_answer_runs_nothing() {
    // AC 34
    if !have_script() {
        return;
    }
    for answer in ["n", "", "maybe"] {
        let world = World::new();
        let (code, output) = world.answered(answer, &[]);
        assert_eq!(code, Some(2), "{answer:?}: {output}");
        assert!(output.contains("Spend up to"), "{output}");
        assert_eq!(world.ran(), 0, "{answer:?}");
    }
    for answer in ["y", "YES"] {
        let world = World::new();
        let (_, output) = world.answered(answer, &[]);
        assert_eq!(world.ran(), 2, "{answer}: {output}");
    }
}

#[test]
fn the_docker_argv_and_environment_are_exactly_the_allow_lists() {
    // AC 67, AC 37 (CLI part), AC 84.1, AC 79
    if !have_script() {
        return;
    }
    let world = World::new();
    let (code, output) = world.answered("y", &["--keep"]);
    assert_eq!(world.ran(), 2, "{output}");
    assert!(code.is_some());
    let argv: Vec<String> = std::fs::read_to_string(world.path("state/run-argv.0"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    let name = argv[4].clone();
    assert!(name.starts_with("fogon-eval-"), "{name}");
    let run_id = name
        .strip_prefix("fogon-eval-")
        .unwrap()
        .strip_suffix("-1")
        .unwrap();
    assert_eq!(run_id.len(), 16);
    let mount = argv[argv.iter().position(|a| a == "--mount").unwrap() + 1].clone();
    let home = world.path("home");
    let prefix = format!(
        "type=bind,source={}/.fogon/eval-runs/{run_id}/fogon-eval-",
        home.canonicalize().unwrap_or(home.clone()).display()
    );
    assert!(
        mount.starts_with(&prefix) || mount.contains(&format!(".fogon/eval-runs/{run_id}/")),
        "{mount}"
    );
    assert!(mount.ends_with(",target=/eval"), "{mount}");
    assert_eq!(
        argv[..21],
        [
            "run",
            "--rm",
            "--init",
            "--name",
            &name,
            "--user",
            "501:501",
            "--read-only",
            "--tmpfs",
            "/tmp:rw,nosuid,nodev,size=512m",
            "--cap-drop",
            "ALL",
            "--security-opt",
            "no-new-privileges",
            "--pids-limit",
            "512",
            "--memory",
            "4g",
            "--cpus",
            "2",
            "--mount",
        ]
    );
    assert_eq!(argv[22], "--workdir");
    assert_eq!(argv[23], "/eval/run");
    assert_environment_arguments(&argv);
    assert_client_environment(&world);
    // The kept roots stay, and say so (84.1).
    assert!(!output.contains(TOKEN));
    assert!(
        home.join(".fogon/eval-runs").join(run_id).is_dir(),
        "--keep keeps the run roots"
    );
    assert!(output.contains("kept:"), "{output}");
}

/// Exactly the environment names the spec lists, the token by name only, then the image id and the
/// provider's arguments; the token's value is nowhere in the argv.
fn assert_environment_arguments(argv: &[String]) {
    let mut at = 24;
    let mut names = Vec::new();
    while argv[at] == "-e" {
        names.push(argv[at + 1].clone());
        at += 2;
    }
    assert_eq!(argv[at - 1], "CLAUDE_CODE_OAUTH_TOKEN");
    names.pop();
    let names: Vec<&str> = names.iter().map(|n| n.split('=').next().unwrap()).collect();
    assert_eq!(
        names,
        [
            "HOME",
            "CARGO_NET_OFFLINE",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
            "DISABLE_TELEMETRY",
            "DISABLE_ERROR_REPORTING",
            "PATH",
            "MULTICA_CLI_PATH",
            "FOGON_AGENT_CLI_STATE",
            "CLAUDE_CONFIG_DIR",
            "GIT_CONFIG_NOSYSTEM",
            "GIT_CONFIG_GLOBAL",
            "GIT_TERMINAL_PROMPT",
            "LANG",
            "TMPDIR",
        ]
    );
    assert_eq!(argv[at], IMAGE_ID);
    assert_eq!(argv[at + 1], "-p");
    assert!(argv.iter().all(|a| !a.contains(TOKEN)));
}

/// The `docker` client's environment: the allow-list and the keychain's token, nothing else.
fn assert_client_environment(world: &World) {
    let env = std::fs::read_to_string(world.path("state/run-env.0")).unwrap();
    let got: Vec<&str> = env
        .lines()
        .filter_map(|l| l.split_once('=').map(|(n, _)| n))
        .filter(|n| !matches!(*n, "PWD" | "SHLVL" | "_" | "OLDPWD"))
        .collect();
    let allowed = [
        "PATH",
        "HOME",
        "USER",
        "DOCKER_HOST",
        "DOCKER_CONTEXT",
        "DOCKER_CONFIG",
        "DOCKER_CERT_PATH",
        "DOCKER_TLS_VERIFY",
        "XDG_RUNTIME_DIR",
        "CLAUDE_CODE_OAUTH_TOKEN",
    ];
    assert!(got.iter().all(|n| allowed.contains(n)), "{got:?}");
    assert!(
        env.contains(&format!("CLAUDE_CODE_OAUTH_TOKEN={TOKEN}")),
        "{env}"
    );
}

#[test]
fn another_invocation_has_other_container_names_and_leaves_no_run_roots() {
    // AC 79, AC 84.1
    if !have_script() {
        return;
    }
    let mut names = Vec::new();
    for _ in 0..2 {
        let world = World::new();
        let (_, output) = world.answered("y", &[]);
        assert_eq!(world.ran(), 2, "{output}");
        let argv = std::fs::read_to_string(world.path("state/run-argv.0")).unwrap();
        let name = argv.lines().nth(4).unwrap().to_owned();
        assert!(!name.contains("developer"), "{name}");
        assert!(!name.contains("out"), "{name}");
        names.push(name);
        assert_eq!(
            std::fs::read_dir(world.path("home/.fogon/eval-runs"))
                .unwrap()
                .count(),
            0,
            "the run roots are removed"
        );
    }
    assert_ne!(names[0], names[1]);
}

#[test]
fn a_run_that_does_not_complete_exits_1_and_the_records_hold_no_token() {
    // AC 84.3, AC 37
    if !have_script() {
        return;
    }
    let world = World::new();
    std::fs::write(world.path("state/exit"), "1").unwrap();
    let stream = std::fs::read_to_string(world.path("state/stream")).unwrap();
    std::fs::write(
        world.path("state/stream"),
        format!("{stream}the token is {TOKEN}\n"),
    )
    .unwrap();
    let (code, output) = world.answered("y", &[]);
    assert_eq!(code, Some(1), "{output}");
    assert!(output.contains("eval run: 2 runs"), "{output}");
    assert!(!output.contains(TOKEN), "{output}");
    // A turn that exited badly says why, with the token redacted (the last line it printed).
    assert!(output.contains("the token is [redacted]"), "{output}");
    let out = world.out_dir();
    let mut files = 0;
    for entry in std::fs::read_dir(&out).unwrap().flatten() {
        files += 1;
        assert!(
            !std::fs::read_to_string(entry.path())
                .unwrap()
                .contains(TOKEN)
        );
    }
    assert_eq!(files, 2);
}

fn interrupted_with(signal: &str) {
    let world = World::new();
    std::fs::write(world.path("state/block"), "").unwrap();
    let out = world.out_dir();
    let (child, mut stdin, reader) = world.in_pty(&["--out", out.to_str().unwrap()]);
    stdin.write_all(b"y\n").unwrap();
    stdin.flush().unwrap();
    // The client of the first run is up: its pid is the one `docker run` was started as.
    let started = Instant::now();
    while !world.path("state/client-pid").exists() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no run started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // The fake client wrote its own `$PPID`: the process that started it, which is `fogon`.
    let fogon_pid = std::fs::read_to_string(world.path("state/client-pid"))
        .unwrap()
        .trim()
        .to_owned();
    assert_ne!(fogon_pid, "");
    let sent = Command::new("kill")
        .args(["-s", signal, &fogon_pid])
        .status()
        .unwrap();
    assert!(sent.success());
    let (code, output) = finish(child, reader, Duration::from_secs(60));
    drop(stdin);
    assert_eq!(code, Some(2), "{signal}: {output}");
    assert_eq!(world.ran(), 1, "{signal}: nothing more starts: {output}");
    let killed = std::fs::read_to_string(world.path("state/killed")).unwrap();
    assert!(killed.starts_with("fogon-eval-"), "{killed}");
    assert!(killed.trim_end().ends_with("-1"), "{killed}");
    assert!(output.contains("(interrupted)"), "{output}");
    let records: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert_eq!(records.len(), 1);
    assert!(
        records[0].contains("\"outcome\": \"crashed\""),
        "{}",
        records[0]
    );
}

#[test]
fn sigint_sigterm_and_sighup_stop_the_running_container_and_start_nothing_more() {
    // AC 78
    if !have_script() {
        return;
    }
    for signal in ["INT", "TERM", "HUP"] {
        interrupted_with(signal);
    }
}

#[test]
fn container_turn_passes_its_arguments_through() {
    // AC 84.6: clap leaves `-p`, ` -x` and `--max-turns 3` alone (the binary then refuses, as it
    // is not in a container).
    if Path::new("/.dockerenv").exists() {
        return;
    }
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["eval", "container-turn", "-p", " -x", "--max-turns", "3"])
        .output()
        .unwrap();
    let (stdout, stderr) = text(&output);
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr.contains("only runs inside the eval container"),
        "{stderr}"
    );
    assert_eq!(stdout, "");
}
