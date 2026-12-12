//! `fogon permissions install` and `check` as a person runs them, on temporary directories.

// Test code may panic; the skip reason is printed on purpose (the spec asks for it).
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)]

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
}

/// A stand-in for `fogon-mcp`: only its path matters here.
const MCP_SERVER: &str = "/bin/ls";

fn fogon(args: &[&str], home: Option<&Path>) -> Run {
    let mut command = Command::new(env!("CARGO_BIN_EXE_fogon"));
    command
        .args(args)
        .env_remove("HOME")
        .env_remove("FOGON_MEMORY_PATH");
    if args.contains(&"install") && !args.contains(&"--mcp-server") {
        command.args(["--mcp-server", MCP_SERVER]);
    }
    if let Some(home) = home {
        command.env("HOME", home);
    }
    let output = command.output().unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

/// A temporary home and a root-owned guard; `None` when run as root.
fn setup() -> Option<(tempfile::TempDir, PathBuf, String)> {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path().canonicalize().unwrap();
    fs::create_dir_all(home.join(".fogon/memory")).unwrap();
    if fs::metadata(&home).unwrap().uid() == 0 {
        println!("skipped: running as root, the guard would count as owned by the installer");
        return None;
    }
    let guard = Path::new("/bin/ls").canonicalize().unwrap();
    Some((tmp, home, guard.to_str().unwrap().to_owned()))
}

#[test]
fn install_refuses_a_bad_stack_command_before_writing() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let dir = home.join("out");
    for (list, message) in [
        ("node,sudo", "stack command not allowed: sudo"),
        ("fogon", "stack command not allowed: fogon"),
        ("bash", "stack command not allowed: bash"),
        ("No De", "stack command invalid: No De"),
    ] {
        let run = fogon(
            &[
                "permissions",
                "install",
                "--dir",
                dir.to_str().unwrap(),
                "--guard",
                &guard,
                "--stack-commands",
                list,
            ],
            Some(&home),
        );
        assert_eq!(run.code, Some(1), "{list}");
        assert!(run.stderr.contains(message), "{list}: {}", run.stderr);
        assert!(!dir.exists(), "{list}");
    }
}

#[test]
fn install_refuses_the_running_binary_as_guard_and_a_relative_dir() {
    let Some((_tmp, home, _guard)) = setup() else {
        return;
    };
    let dir = home.join("out");
    // Without `--guard` the guard is this very binary, which the installing user owns.
    let run = fogon(
        &["permissions", "install", "--dir", dir.to_str().unwrap()],
        Some(&home),
    );
    assert_eq!(run.code, Some(1));
    assert!(run.stderr.contains("unsafe guard"), "{}", run.stderr);
    assert!(!dir.exists());

    let run = fogon(
        &["permissions", "install", "--dir", "relative"],
        Some(&home),
    );
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("must be an absolute path"),
        "{}",
        run.stderr
    );
}

#[test]
fn without_home_and_dir_both_commands_ask_for_dir() {
    for command in ["install", "check"] {
        let run = fogon(&["permissions", command], None);
        assert_eq!(run.code, Some(1));
        assert!(
            run.stderr
                .contains("--dir is required when HOME is not set"),
            "{}",
            run.stderr
        );
    }
}

#[test]
fn check_without_an_install_names_the_missing_manifest() {
    let Some((_tmp, home, _guard)) = setup() else {
        return;
    };
    let run = fogon(
        &["permissions", "check", "--dir", home.to_str().unwrap()],
        None,
    );
    assert_eq!(run.code, Some(1));
    assert_eq!(
        run.stderr.trim(),
        format!("manifest: missing {}/permissions.json", home.display())
    );
}

const FACTORY_HEAD: &str = "orchestrator:\n  mode: remote\n  url: https://orchestrator.example.com\nproviders: [claude-code]\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n";

/// A project with an agent, its home repository and `extra` lines after it.
fn project_yaml(name: &str, extra: &str) -> String {
    format!(
        "projects:\n  - name: {name}\n    agent_profile: frontier\n    repos:\n      - url: https://github.com/example/{name}\n        home: true\n{extra}"
    )
}

/// `fogon permissions <args>` with a factory file made of the head plus `tail`.
fn with_factory(home: &Path, tail: &str, args: &[&str]) -> Run {
    let config = home.join("factory.yaml");
    fs::write(&config, format!("{FACTORY_HEAD}{tail}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap(), "permissions"])
        .args(args)
        .env("HOME", home)
        .env_remove("FOGON_MEMORY_PATH")
        .output()
        .unwrap();
    Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    }
}

fn install_args(guard: &str) -> Vec<&str> {
    vec!["install", "--guard", guard, "--mcp-server", MCP_SERVER]
}

fn station_file(home: &Path, station: &str, file: &str) -> PathBuf {
    home.join(".fogon/stations").join(station).join(file)
}

#[test]
fn install_writes_one_station_per_project_and_check_reports_drift() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "") + &project_yaml("bakery", "").replace("projects:\n", "");
    let run = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let dir = home.join(".fogon");
    assert!(
        run.stdout
            .contains(&format!("installed into {}", dir.display()))
    );
    assert!(run.stdout.contains(&format!(
        "exec '{guard}' guard --policy '{}/stations/kitchen/policy.json'",
        dir.display()
    )));
    assert!(run.stdout.contains("hook: [ -f "));
    assert!(station_file(&home, "kitchen", "claude/settings.json").is_file());
    assert!(!dir.join("roles").exists());

    let path = station_file(&home, "kitchen", "mcp.json");
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let server = &value["mcpServers"]["fogon"];
    // The installed path is canonical: `/bin/ls` is a symlink on some systems.
    let canonical = fs::canonicalize(MCP_SERVER).unwrap();
    assert_eq!(server["command"], canonical.to_str().unwrap());
    // `fogon-mcp serve` takes no flag: the run's gateway and secret come from its environment.
    assert_eq!(server["args"], serde_json::json!(["serve"]));
    // The database's directory exists and only its user can enter it.
    let brasa = fs::metadata(home.join(".fogon/brasa")).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&brasa.permissions()) & 0o777,
        0o700
    );

    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    assert!(
        check.stdout.starts_with("ok: permissions match fogon "),
        "{}",
        check.stdout
    );

    fs::write(&path, "{}").unwrap();
    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(1));
    assert!(check.stderr.contains("differs "), "{}", check.stderr);
    fs::remove_file(&path).unwrap();
    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(1));
    assert!(
        check
            .stderr
            .contains(&format!("missing {}", path.display())),
        "{}",
        check.stderr
    );
}

#[test]
fn attribution_is_on_by_default_and_a_factory_key_turns_it_off() {
    let settings = |extra: &str| -> Option<String> {
        let (_tmp, home, guard) = setup()?;
        let tail = format!("{extra}{}", project_yaml("kitchen", ""));
        let run = with_factory(&home, &tail, &install_args(&guard));
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        Some(fs::read_to_string(station_file(&home, "kitchen", "claude/settings.json")).unwrap())
    };
    if let Some(text) = settings("") {
        assert!(text.contains("Co-authored-by: fogondev-agent <"), "{text}");
        assert!(text.contains("Built with [Fogón](https://fogon.dev)"));
    }
    if let Some(text) = settings("attribution: false\n") {
        assert!(!text.contains("fogondev-agent"), "{text}");
    }
}

#[test]
fn the_memory_path_comes_from_the_flag_then_the_environment_then_the_default() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "");
    let read = |home: &Path| -> String {
        let text = fs::read_to_string(home.join(".fogon/permissions.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["mcp"]["memory"].as_str().unwrap().to_owned()
    };
    let from_flag = home.join(".fogon/flag/memory.db");
    let from_env = home.join(".fogon/env/memory.db");
    fs::create_dir_all(home.join(".fogon/flag")).unwrap();
    fs::create_dir_all(home.join(".fogon/env")).unwrap();

    let mut args = install_args(&guard);
    with_factory(&home, &tail, &args);
    assert_eq!(
        read(&home),
        home.join(".fogon/brasa/memory.db").to_str().unwrap()
    );

    let config = home.join("factory.yaml");
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap(), "permissions"])
        .args(&args)
        .env("HOME", &home)
        .env("FOGON_MEMORY_PATH", &from_env)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(read(&home), from_env.to_str().unwrap());

    args.extend(["--memory", from_flag.to_str().unwrap()]);
    let run = with_factory(&home, &tail, &args);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(read(&home), from_flag.to_str().unwrap());
}

#[test]
fn a_memory_path_outside_the_fogon_directory_is_refused_and_nothing_is_written() {
    let Some((tmp, home, guard)) = setup() else {
        return;
    };
    let outside = tmp.path().canonicalize().unwrap().join("elsewhere");
    fs::create_dir_all(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, home.join(".fogon/link")).unwrap();
    let tail = project_yaml("kitchen", "");
    let dir = home.join("out");
    for chosen in [
        outside.to_str().unwrap().to_owned(),
        home.join(".fogon/../elsewhere").display().to_string(),
        home.join(".fogon/link").display().to_string(),
        home.join(".fogon").display().to_string(),
        home.display().to_string(),
    ] {
        fs::create_dir_all(home.join("elsewhere")).unwrap();
        let mut args = install_args(&guard);
        args.extend(["--dir", dir.to_str().unwrap(), "--memory", &chosen]);
        let run = with_factory(&home, &tail, &args);
        assert_eq!(run.code, Some(1), "{chosen}");
        assert!(run.stderr.contains("outside"), "{chosen}: {}", run.stderr);
        assert!(!dir.exists(), "{chosen}");
    }
}

/// The guard as the hook runs it, with the policy `install` wrote: a command nobody listed is
/// refused, and what the agent may run is unchanged.
#[test]
fn the_installed_guard_refuses_an_unlisted_command_and_allows_git() {
    use std::io::Write;
    use std::process::Stdio;

    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let run = with_factory(&home, &project_yaml("kitchen", ""), &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let hook = |command: &str| {
        let event = serde_json::json!({
            "tool_name": "Bash", "tool_input": {"command": command}, "cwd": &home,
        });
        let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .args(["guard", "--policy"])
            .arg(station_file(&home, "kitchen", "policy.json"))
            .env("HOME", &home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(event.to_string().as_bytes())
            .unwrap();
        let output = child.wait_with_output().unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (code, stderr) = hook("fogon-unlisted-tool --flag");
    assert_eq!(code, Some(2));
    assert!(
        stderr.contains(
            "fogon policy (kitchen): command not allowed for this agent: fogon-unlisted-tool"
        ),
        "{stderr}"
    );
    let (code, stderr) = hook("git status");
    assert_eq!(code, Some(0), "{stderr}");
}

/// The sandbox lets the agent reach the factory's orchestrator, and nothing else of the file.
#[test]
fn the_sandbox_allows_the_factory_orchestrator_host() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "");
    let run = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let text = fs::read_to_string(station_file(&home, "kitchen", "claude/settings.json")).unwrap();
    let settings: serde_json::Value = serde_json::from_str(&text).unwrap();
    let domains = settings["sandbox"]["network"]["allowedDomains"]
        .as_array()
        .unwrap();
    assert!(
        domains.contains(&serde_json::json!("orchestrator.example.com")),
        "{domains:?}"
    );
    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

/// The settings carry no `UserPromptSubmit` hook: the runtime clones the repositories now.
#[test]
fn the_settings_have_no_clone_hook() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "      - url: https://github.com/example/docs\n");
    let run = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let text = fs::read_to_string(station_file(&home, "kitchen", "claude/settings.json")).unwrap();
    assert!(
        !text.contains("prepare-run") && !text.contains("UserPromptSubmit"),
        "{text}"
    );
}

#[test]
fn install_takes_stack_commands_from_the_factory_and_the_flag_wins() {
    let policy_of = |extra: &str, flags: &[&str]| -> Option<(Run, String)> {
        let (_tmp, home, guard) = setup()?;
        let tail = format!("{extra}{}", project_yaml("kitchen", ""));
        let mut args = install_args(&guard);
        args.extend(flags);
        let run = with_factory(&home, &tail, &args);
        let policy =
            fs::read_to_string(station_file(&home, "kitchen", "policy.json")).unwrap_or_default();
        Some((run, policy))
    };
    if let Some((run, policy)) = policy_of("stack_commands:\n  - cargo\n  - make\n", &[]) {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert!(
            policy.contains("\"cargo\"") && policy.contains("\"make\""),
            "{policy}"
        );
        assert!(
            run.stdout.contains("stack commands (factory): cargo,make"),
            "{}",
            run.stdout
        );
    }
    if let Some((run, policy)) = policy_of(
        "stack_commands:\n  - cargo\n",
        &["--stack-commands", "node"],
    ) {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        assert!(
            policy.contains("\"node\"") && !policy.contains("\"cargo\""),
            "{policy}"
        );
        assert!(
            run.stdout
                .contains("stack commands (--stack-commands): node"),
            "{}",
            run.stdout
        );
    }
}

#[test]
fn an_invalid_stack_command_in_the_factory_writes_nothing() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = format!("stack_commands:\n  - sudo\n{}", project_yaml("kitchen", ""));
    let run = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(run.code, Some(1), "{}", run.stdout);
    assert!(run.stderr.contains("stack_commands[0]"), "{}", run.stderr);
    assert!(!home.join(".fogon/permissions.json").exists());
    assert!(!home.join(".fogon/stations").exists());
}

/// D82: `--no-os-sandbox` turns Claude Code's OS sandbox off, the manifest records it and `check`
/// finds no drift; without the flag the sandbox stays on and the manifest has no new key.
#[test]
fn no_os_sandbox_turns_the_os_sandbox_off_and_check_agrees() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "");
    let settings = |home: &Path| -> serde_json::Value {
        serde_json::from_str(
            &fs::read_to_string(station_file(home, "kitchen", "claude/settings.json")).unwrap(),
        )
        .unwrap()
    };
    let manifest = |home: &Path| fs::read_to_string(home.join(".fogon/permissions.json")).unwrap();

    let run = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(settings(&home)["sandbox"]["enabled"], true);
    assert_eq!(settings(&home)["sandbox"]["failIfUnavailable"], true);
    assert!(!manifest(&home).contains("os_sandbox"));

    let mut off = install_args(&guard);
    off.push("--no-os-sandbox");
    let run = with_factory(&home, &tail, &off);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(settings(&home)["sandbox"]["enabled"], false);
    assert_eq!(settings(&home)["sandbox"]["failIfUnavailable"], false);
    assert!(manifest(&home).contains("\"os_sandbox\": false"));
    // The guard is still the hook: separation of duties does not depend on the OS sandbox.
    assert!(
        settings(&home)["hooks"]["PreToolUse"]
            .to_string()
            .contains("guard --policy"),
        "{}",
        settings(&home)
    );
    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

/// D83: `--open-commands` writes `open_commands` into the policy, the manifest records it and
/// `check` finds no drift; without the flag neither has the key.
#[test]
fn open_commands_opens_the_policy_and_check_agrees() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "");
    let policy =
        |home: &Path| fs::read_to_string(station_file(home, "kitchen", "policy.json")).unwrap();
    let manifest = |home: &Path| fs::read_to_string(home.join(".fogon/permissions.json")).unwrap();

    let run = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        !policy(&home).contains("open_commands"),
        "{}",
        policy(&home)
    );
    assert!(!manifest(&home).contains("open_commands"));

    let mut open = install_args(&guard);
    open.push("--open-commands");
    let run = with_factory(&home, &tail, &open);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        policy(&home).contains("\"open_commands\": true"),
        "{}",
        policy(&home)
    );
    assert!(manifest(&home).contains("\"open_commands\": true"));
    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

#[test]
fn install_puts_the_skills_next_to_the_settings_and_is_idempotent() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let tail = project_yaml("kitchen", "");
    let first = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    for skill in [
        "security",
        "architecture",
        "infra",
        "frontend",
        "backend",
        "qa",
    ] {
        let file = station_file(&home, "kitchen", &format!("claude/skills/{skill}/SKILL.md"));
        let text = fs::read_to_string(&file).unwrap();
        assert!(
            text.starts_with(&format!("---\nname: {skill}\n")),
            "{}",
            file.display()
        );
    }
    assert!(
        first.stdout.contains("skills/security/SKILL.md"),
        "{}",
        first.stdout
    );
    let second = with_factory(&home, &tail, &install_args(&guard));
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    let check = with_factory(&home, &tail, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

const LOCAL_HEAD: &str = "orchestrator:\n  mode: local\nproviders: [claude-code]\nagent_profiles:\n  - name: frontier\n    provider: claude-code\n";

/// Puts projects in the local orchestrator's state database, as `fogon apply` or the app would.
fn seed_orchestrator(home: &Path, names: &[&str]) {
    use fogon_core::work::application::WorkStore;
    use fogon_core::work::domain::{AgentProfile, KeyPrefix, Project, Repo};
    let path = home.join(".fogon/state.db");
    tokio::runtime::Runtime::new().unwrap().block_on(async {
        let store = fogon_sqlite::SqliteWorkStore::open(&path).await.unwrap();
        for (at, name) in names.iter().enumerate() {
            let prefix = KeyPrefix::new(&format!(
                "P{}",
                char::from(b'A' + u8::try_from(at).unwrap())
            ))
            .unwrap();
            let mut project = Project::new(name, prefix, AgentProfile::new("claude-code"));
            project.repos = vec![Repo {
                url: format!("https://github.com/example/{name}"),
                home: true,
            }];
            store.put_project(&project).await.unwrap();
        }
    });
}

#[test]
fn install_makes_a_station_for_a_project_only_the_orchestrator_holds() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    // `shop` is in no file: it was made through the API, the app or `fogon apply`.
    seed_orchestrator(&home, &["kitchen", "shop"]);
    let tail = project_yaml("kitchen", "");
    let config = home.join("factory.yaml");
    fs::write(&config, format!("{LOCAL_HEAD}{tail}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap(), "permissions"])
        .args(install_args(&guard))
        .env("HOME", &home)
        .env_remove("FOGON_MEMORY_PATH")
        .output()
        .unwrap();
    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(station_file(&home, "shop", "policy.json").is_file());
    assert!(station_file(&home, "shop", "claude/settings.json").is_file());
    assert!(station_file(&home, "kitchen", "policy.json").is_file());
    let mcp: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(station_file(&home, "shop", "mcp.json")).unwrap())
            .unwrap();
    assert_eq!(
        mcp["mcpServers"]["fogon"]["args"],
        serde_json::json!(["serve"])
    );
}

#[test]
fn a_legacy_project_gets_the_same_policy_whether_or_not_the_orchestrator_is_read() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let config = home.join("factory.yaml");
    fs::write(
        &config,
        format!("{LOCAL_HEAD}{}", project_yaml("kitchen", "")),
    )
    .unwrap();
    let install = || {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .args(["--config", config.to_str().unwrap(), "permissions"])
            .args(install_args(&guard))
            .env("HOME", &home)
            .env_remove("FOGON_MEMORY_PATH")
            .output()
            .unwrap();
        assert_eq!(
            output.status.code(),
            Some(0),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let files = ["policy.json", "claude/settings.json", "mcp.json"];
        files.map(|file| fs::read_to_string(station_file(&home, "kitchen", file)).unwrap())
    };
    // No state database yet: the factory's own list, as before.
    let before = install();
    seed_orchestrator(&home, &["kitchen"]);
    assert_eq!(install(), before);
}
