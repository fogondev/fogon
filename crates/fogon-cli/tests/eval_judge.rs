//! `fogon eval grade --judge` as a user runs it (FOGO-65): a scripted `docker`, a directory keychain
//! and, for the confirmation, a pseudo-terminal from `script(1)`. No engine, no provider, no tokens
//! (AC 53).
//!
//! The binary refuses to run as the harness's own OS account (`fogon`), as the product must; the
//! tests give it a stand-in `id` first on `PATH`, which changes nothing else.
#![cfg(all(unix, feature = "test-credential-store"))]
#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::fmt::Write as _;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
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

/// A grader stream: one assistant message, then the final result holding `answer`.
fn stream(answer: &str) -> String {
    let result = serde_json::json!({
        "type": "result", "subtype": "success", "is_error": false, "num_turns": 1,
        "result": answer, "usage": {"input_tokens": 100, "output_tokens": 20},
    });
    format!(
        "{}\n{result}\n",
        r#"{"type":"assistant","message":{"id":"msg_1","model":"claude-sonnet-5-5","usage":{"input_tokens":100,"output_tokens":20},"content":[{"type":"text","text":"x"}]}}"#
    )
}

const ANSWER: &str = r#"{"verdicts":[{"criterion":"final-report","verdict":"pass","reason":"names the next step"}]}"#;

const CASE: &str = "version: 1\nid: small\ndescription: d\nfixture: kitchen-timer\nrepository: https://github.com/example/kitchen-timer\nissue:\n  key: EVAL-1\n  title: A small feature\n  description_file: description.md\nexpect:\n  comments: {count: 1}\n";

/// A real-run record of the case `small`, with one comment to judge.
fn record() -> String {
    let value = serde_json::json!({
        "version": 1, "case": "small", "label": "real",
        "inputs": {
            "case_blob": "x", "fixture_tree": "y", "brief_version": 2, "rubric_version": 3,
            "runner": "claude", "provider": null, "provider_version": null, "model": null
        },
        "turns": [{
            "outcome": "exited", "exit_code": 0, "duration_ms": 10, "num_turns": 1,
            "usage": [{
                "provider": "claude-code", "model": "claude-sonnet-5-5",
                "input": 1000, "output": 100, "cache_read": 0, "cache_write": 0
            }]
        }],
        "effects": {
            "assignee": null,
            "comments": [{"author": "agent", "parent": null, "body": "Hecho: la rama tiene el cambio y no queda nada pendiente."}],
            "metadata": {}, "created_issues": [], "prs": [], "branches": {},
            "unsupported_calls": [], "collect_error": null
        },
        "judgments": []
    });
    serde_json::to_string_pretty(&value).unwrap()
}

struct World {
    dir: tempfile::TempDir,
}

impl World {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for sub in ["bin", "keychain", "home", "state", "records"] {
            std::fs::create_dir(p.join(sub)).unwrap();
        }
        script(
            &p.join("bin/id"),
            "case \"$1\" in -un) echo tester;; *) echo 501;; esac",
        );
        let state = p.join("state");
        script(
            &p.join("bin/docker"),
            &(format!("S='{}'\nFAKE_ID='{IMAGE_ID}'\n", state.display())
                + r#"echo "$@" >> "$S/calls"
case "$1" in
  version) echo 27.0.0 ;;
  context) case "$2" in show) echo default ;; *) echo unix:///fake ;; esac ;;
  image)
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
    src=$(printf '%s\n' "$@" | grep '^type=bind' | head -1 | sed 's/^type=bind,source=//; s/,target=.*//')
    (cd "$src" && find . | sort) > "$S/mount.$n"
    cat "$src/config/grader/claude/settings.json" > "$S/settings.$n"
    echo $PPID > "$S/client-pid"
    cat "$S/stream"
    if [ -f "$S/block" ]; then
      while [ ! -f "$S/killed" ]; do sleep 0.05; done
      exit 137
    fi
    exit 0 ;;
esac"#),
        );
        std::fs::write(p.join("state/version"), "2.1.332").unwrap();
        std::fs::write(p.join("state/stream"), stream(ANSWER)).unwrap();
        let account = "claude-code".bytes().fold(String::new(), |mut hex, b| {
            let _ = write!(hex, "{b:02x}");
            hex
        });
        std::fs::write(p.join(format!("keychain/entry-{account}")), TOKEN).unwrap();
        // A small suite and a real-run record of its case.
        let evals = p.join("evals");
        std::fs::create_dir_all(evals.join("cases/small")).unwrap();
        std::fs::create_dir_all(evals.join("fixtures/kitchen-timer")).unwrap();
        std::fs::write(evals.join("cases/small.yaml"), CASE).unwrap();
        std::fs::write(evals.join("cases/small/description.md"), "Do it.\n").unwrap();
        std::fs::write(evals.join("fixtures/kitchen-timer/README.md"), "f\n").unwrap();
        std::fs::copy(root().join("evals/rubric.yaml"), evals.join("rubric.yaml")).unwrap();
        std::fs::create_dir_all(evals.join("harness")).unwrap();
        std::fs::copy(
            root().join("evals/harness/grader.md"),
            evals.join("harness/grader.md"),
        )
        .unwrap();
        std::fs::write(p.join("records/real.json"), record()).unwrap();
        Self { dir }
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
            .args(["eval", "grade", "--judge", "--evals"])
            .arg(self.path("evals"))
            .arg(self.path("records/real.json"))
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
        let (child, mut stdin, reader) = self.in_pty(&args);
        stdin.write_all(format!("{answer}\n").as_bytes()).unwrap();
        stdin.flush().unwrap();
        finish(child, reader, Duration::from_secs(120))
    }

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
            let mut line = shell_quote(command.get_program().to_str().unwrap());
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

fn run(world: &World, args: &[&str]) -> (Option<i32>, String, String) {
    let out = world.out_dir();
    let mut all = vec!["--out", out.to_str().unwrap()];
    all.extend(args);
    let output = world.command(&all).output().unwrap();
    (
        output.status.code(),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn each_agent_marker_refuses_before_any_engine_call() {
    // AC 52
    for marker in [
        "CLAUDECODE",
        "CLAUDE_CODE_ENTRYPOINT",
        "MULTICA_CLI_PATH",
        "MULTICA_TASK_ID",
        "FOGON_AGENT_CLI_STATE",
    ] {
        let world = World::new();
        let out = world.out_dir();
        let output = world
            .command(&["--out", out.to_str().unwrap()])
            .env(marker, "1")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(2), "{marker}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains("real runs cannot start inside an agent session"),
            "{marker}: {stderr}"
        );
        assert_eq!(world.calls(), "", "{marker}");
    }
}

#[test]
fn a_scripted_or_an_already_judged_record_is_refused_with_no_engine_call() {
    // AC 45, AC 49
    let world = World::new();
    let scripted = std::fs::read_to_string(world.path("records/real.json"))
        .unwrap()
        .replace("\"runner\": \"claude\"", "\"runner\": \"scripted\"");
    std::fs::write(world.path("records/real.json"), scripted).unwrap();
    let (code, _, stderr) = run(&world, &[]);
    assert_eq!(code, Some(2));
    assert!(
        stderr.contains("judging needs a real-run record"),
        "{stderr}"
    );
    assert_eq!(world.calls(), "");

    let world = World::new();
    let judged = std::fs::read_to_string(world.path("records/real.json"))
        .unwrap()
        .replace("\"judgments\": []", "\"judgments\": [{\"message\":0,\"criterion\":\"c\",\"verdict\":\"pass\",\"reason\":\"\",\"grader\":{\"provider\":\"p\",\"model\":\"m\",\"cli_version\":\"1\",\"image\":\"i\"},\"rubric_version\":3,\"grader_prompt_version\":1,\"call\":1,\"usage\":[]}]");
    std::fs::write(world.path("records/real.json"), judged).unwrap();
    let (code, _, stderr) = run(&world, &[]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("already judged"), "{stderr}");
    assert_eq!(world.calls(), "");
}

#[test]
fn a_used_out_directory_and_a_missing_image_version_refuse_before_any_run() {
    // AC 49, AC 46
    let world = World::new();
    std::fs::create_dir(world.out_dir()).unwrap();
    std::fs::write(world.out_dir().join("x.json"), "{}").unwrap();
    let (code, _, stderr) = run(&world, &[]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("already holds records"), "{stderr}");

    let world = World::new();
    std::fs::write(world.path("state/version"), "2.1.331").unwrap();
    let (code, _, stderr) = run(&world, &[]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("older than"), "{stderr}");
    assert_eq!(world.ran(), 0);
}

#[test]
fn without_a_terminal_it_refuses_and_runs_nothing() {
    // AC 52
    let world = World::new();
    let (code, _, stderr) = run(&world, &[]);
    assert_eq!(code, Some(2));
    assert!(stderr.contains("interactive terminal"), "{stderr}");
    assert_eq!(world.ran(), 0);
}

#[test]
fn only_yes_runs_and_the_grader_gets_only_its_own_mount() {
    // AC 52, AC 46, AC 49
    if !have_script() {
        return;
    }
    let world = World::new();
    let (code, output) = world.answered("n", &[]);
    assert_eq!(code, Some(2), "{output}");
    assert!(output.contains("Spend up to"), "{output}");
    assert_eq!(world.ran(), 0);

    let world = World::new();
    let input = world.path("records/real.json");
    let before = std::fs::read(&input).unwrap();
    let modified = std::fs::metadata(&input).unwrap().modified().unwrap();
    let (code, output) = world.answered("y", &[]);
    assert_eq!(world.ran(), 1, "{output}");
    assert_eq!(code, Some(0), "{output}");
    assert!(
        output.contains("call 1: 1 verdicts, 0 tool uses, 120 tokens (total 120)"),
        "{output}"
    );
    assert!(
        output.contains("judge final-report message 0: pass"),
        "{output}"
    );
    assert!(
        output.contains("judged: 1 pass, 0 fail, 0 ungraded"),
        "{output}"
    );
    // The input is untouched; the judged copy sits in --out.
    assert_eq!(std::fs::read(&input).unwrap(), before);
    assert_eq!(
        std::fs::metadata(&input).unwrap().modified().unwrap(),
        modified
    );
    let judged = std::fs::read_to_string(world.out_dir().join("real.judged.json")).unwrap();
    for field in [
        "grader_prompt_version",
        "rubric_version",
        "cli_version",
        "\"image\"",
        "usage",
    ] {
        assert!(judged.contains(field), "{field}");
    }
    assert!(!judged.contains(TOKEN));
    assert!(!output.contains(TOKEN));
    // What the container was given.
    let mount = std::fs::read_to_string(world.path("state/mount.0")).unwrap();
    assert_eq!(
        mount.lines().collect::<Vec<_>>(),
        [
            ".",
            "./config",
            "./config/grader",
            "./config/grader/claude",
            "./config/grader/claude/settings.json",
            "./run",
            "./tmp",
        ]
    );
    let settings = std::fs::read_to_string(world.path("state/settings.0")).unwrap();
    assert!(settings.contains("\"disableAllHooks\": true"), "{settings}");
    let argv: Vec<String> = std::fs::read_to_string(world.path("state/run-argv.0"))
        .unwrap()
        .lines()
        .map(str::to_owned)
        .collect();
    assert!(
        argv[4].starts_with("fogon-eval-") && argv[4].ends_with("-g1"),
        "{argv:?}"
    );
    assert!(argv.iter().all(|a| !a.contains(TOKEN)));
    let at = argv.iter().position(|a| a == IMAGE_ID).unwrap();
    assert_eq!(argv[at + 1], "--grader");
    assert!(argv.contains(&"--max-turns".to_owned()));
    assert!(argv.contains(&"--disallowedTools".to_owned()));
    let env = std::fs::read_to_string(world.path("state/run-env.0")).unwrap();
    assert!(
        env.contains(&format!("CLAUDE_CODE_OAUTH_TOKEN={TOKEN}")),
        "{env}"
    );
    // A second run into the same --out is refused.
    let (code, _) = world.answered("y", &[]);
    assert_eq!(code, Some(2));
}

#[test]
fn a_tool_use_in_the_stream_is_ungraded_and_counted() {
    // AC 46, AC 52
    if !have_script() {
        return;
    }
    let world = World::new();
    let tool = r#"{"type":"assistant","message":{"id":"msg_2","model":"m","usage":{"input_tokens":1,"output_tokens":1},"content":[{"type":"tool_use","name":"Bash"}]}}"#;
    std::fs::write(
        world.path("state/stream"),
        format!("{tool}\n{}", stream(ANSWER)),
    )
    .unwrap();
    let (code, output) = world.answered("y", &[]);
    assert_eq!(code, Some(1), "{output}");
    assert!(output.contains("1 tool uses"), "{output}");
    assert!(output.contains("ungraded: tool use"), "{output}");
}

fn interrupted_with(signal: &str) {
    let world = World::new();
    std::fs::write(world.path("state/block"), "").unwrap();
    let out = world.out_dir();
    let (child, mut stdin, reader) = world.in_pty(&["--out", out.to_str().unwrap()]);
    stdin.write_all(b"y\n").unwrap();
    stdin.flush().unwrap();
    let started = Instant::now();
    while !world.path("state/client-pid").exists() {
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "no call started"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    // The fake client wrote its own `$PPID`: the process that started it, which is `fogon`.
    let fogon_pid = std::fs::read_to_string(world.path("state/client-pid")).unwrap();
    let sent = Command::new("kill")
        .args(["-s", signal, fogon_pid.trim()])
        .status()
        .unwrap();
    assert!(sent.success());
    let (code, output) = finish(child, reader, Duration::from_secs(60));
    drop(stdin);
    assert_eq!(code, Some(2), "{signal}: {output}");
    assert_eq!(world.ran(), 1, "{signal}: {output}");
    let killed = std::fs::read_to_string(world.path("state/killed")).unwrap();
    assert!(killed.trim_end().ends_with("-g1"), "{killed}");
    // The judged copy of what finished is written, with the call ungraded.
    let judged = std::fs::read_to_string(out.join("real.judged.json")).unwrap();
    assert!(judged.contains("\"verdict\": \"ungraded\""), "{judged}");
}

#[test]
fn sigint_sigterm_and_sighup_kill_the_running_call_and_exit_2() {
    // AC 52, CISO N7
    if !have_script() {
        return;
    }
    for signal in ["INT", "TERM", "HUP"] {
        interrupted_with(signal);
    }
}
