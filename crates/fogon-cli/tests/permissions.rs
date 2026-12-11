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
fn install_then_check_with_the_default_directory() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let run = fogon(
        &[
            "permissions",
            "install",
            "--guard",
            &guard,
            "--stack-commands",
            "node,npm,cargo",
        ],
        Some(&home),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let dir = home.join(".fogon");
    assert!(
        run.stdout
            .contains(&format!("installed into {}", dir.display()))
    );
    assert!(
        run.stdout
            .contains(&format!("wrote {}", dir.join("permissions.json").display()))
    );
    assert!(run.stdout.contains(&format!(
        "hook: {guard} guard --policy {}/roles/chief-of-staff/policy.json",
        dir.display()
    )));
    assert!(dir.join("roles/developer/claude/settings.json").is_file());
    assert_eq!(run.stderr, "");

    let check = fogon(&["permissions", "check"], Some(&home));
    assert_eq!(check.code, Some(0), "{}", check.stderr);
    assert!(
        check.stdout.starts_with("ok: permissions match fogon "),
        "{}",
        check.stdout
    );

    fs::write(dir.join("roles/ciso/policy.json"), "{}").unwrap();
    let check = fogon(
        &["permissions", "check", "--dir", dir.to_str().unwrap()],
        None,
    );
    assert_eq!(check.code, Some(1));
    assert!(check.stderr.contains("differs "), "{}", check.stderr);
    assert_eq!(check.stdout, "");
}

/// Installs with a factory file holding `extra` and returns the generated developer settings.
fn settings_with_factory(extra: &str) -> Option<String> {
    let (_tmp, home, guard) = setup()?;
    let config = home.join("factory.yaml");
    fs::write(
        &config,
        format!(
            "orchestrator:\n  type: multica\n  url: https://multica.example.com\n  token: ${{MULTICA_API_TOKEN}}\n  workspace: ws\n{extra}"
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap()])
        .args(["permissions", "install", "--guard", &guard])
        .args(["--mcp-server", MCP_SERVER])
        .env_remove("FOGON_MEMORY_PATH")
        .env("HOME", &home)
        .env("MULTICA_API_TOKEN", "t")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    Some(fs::read_to_string(home.join(".fogon/roles/developer/claude/settings.json")).unwrap())
}

#[test]
fn attribution_is_on_by_default_and_a_factory_key_turns_it_off() {
    if let Some(settings) = settings_with_factory("") {
        assert!(
            settings.contains("Co-authored-by: fogondev-agent <"),
            "{settings}"
        );
        assert!(settings.contains("Built with [Fogón](https://fogon.dev)"));
        assert!(settings.contains("Co-Authored-By: Claude <noreply@anthropic.com>"));
        assert!(settings.contains("Generated with [Claude Code](https://claude.com/claude-code)"));
    }
    if let Some(settings) = settings_with_factory("attribution: true\n") {
        assert!(settings.contains("fogondev-agent"));
    }
    if let Some(settings) = settings_with_factory("attribution: false\n") {
        assert!(!settings.contains("attribution"), "{settings}");
        assert!(!settings.contains("fogondev-agent"));
    }
}

#[test]
fn install_without_a_factory_file_keeps_attribution_on() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let missing = home.join("none.yaml");
    let run = fogon(
        &[
            "--config",
            missing.to_str().unwrap(),
            "permissions",
            "install",
            "--guard",
            &guard,
        ],
        Some(&home),
    );
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let settings =
        fs::read_to_string(home.join(".fogon/roles/developer/claude/settings.json")).unwrap();
    assert!(settings.contains("Built with [Fogón](https://fogon.dev)"));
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

const FACTORY_HEAD: &str = "orchestrator:\n  type: multica\n  url: https://multica.example.com\n  token: ${MULTICA_API_TOKEN}\n  workspace: ws\nproviders: [claude-code]\nruntimes:\n  - name: local\n    type: host\n    machine: m1\nagents:\n";

fn agent_yaml(name: &str, role: &str) -> String {
    format!("  - name: {name}\n    role: {role}\n    provider: claude-code\n    runtime: local\n")
}

/// `fogon permissions <args>` with a factory file made of `agents`.
fn with_factory(home: &Path, agents: &str, args: &[&str]) -> Run {
    let config = home.join("factory.yaml");
    fs::write(&config, format!("{FACTORY_HEAD}{agents}")).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap(), "permissions"])
        .args(args)
        .env("HOME", home)
        .env("MULTICA_API_TOKEN", "t")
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

#[test]
fn install_writes_each_roles_mcp_json_and_check_reports_drift() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let agents = agent_yaml("arch", "architect") + &agent_yaml("dev", "developer");
    let run = with_factory(&home, &agents, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);

    let path = home.join(".fogon/roles/architect/mcp.json");
    assert!(run.stdout.contains(&format!("wrote {}", path.display())));
    let value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let server = &value["mcpServers"]["fogon-memory"];
    // The installed path is canonical: `/bin/ls` is a symlink on some systems.
    let canonical = fs::canonicalize(MCP_SERVER).unwrap();
    assert_eq!(server["command"], canonical.to_str().unwrap());
    let db = home.join(".fogon/brasa/memory.db");
    assert_eq!(
        server["args"],
        serde_json::json!([
            "serve",
            "--project",
            "default",
            "--role",
            "architect",
            "--agent",
            "arch",
            "--db",
            db,
            "--budget",
            "12000"
        ])
    );
    // The database's directory exists and only its user can enter it.
    let brasa = fs::metadata(home.join(".fogon/brasa")).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&brasa.permissions()) & 0o777,
        0o700
    );
    assert!(!home.join(".fogon/roles/ciso/mcp.json").exists());

    let check = with_factory(&home, &agents, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);

    fs::write(&path, "{}").unwrap();
    let check = with_factory(&home, &agents, &["check"]);
    assert_eq!(check.code, Some(1));
    assert!(check.stderr.contains("differs "), "{}", check.stderr);
    fs::remove_file(&path).unwrap();
    let check = with_factory(&home, &agents, &["check"]);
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
fn the_memory_path_comes_from_the_flag_then_the_environment_then_the_default() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let agents = agent_yaml("dev", "developer");
    let read = |home: &Path| -> String {
        let text = fs::read_to_string(home.join(".fogon/roles/developer/mcp.json")).unwrap();
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        value["mcpServers"]["fogon-memory"]["args"][8]
            .as_str()
            .unwrap()
            .to_owned()
    };
    let from_flag = home.join(".fogon/flag/memory.db");
    let from_env = home.join(".fogon/env/memory.db");
    fs::create_dir_all(home.join(".fogon/flag")).unwrap();
    fs::create_dir_all(home.join(".fogon/env")).unwrap();

    let mut args = install_args(&guard);
    with_factory(&home, &agents, &args);
    assert_eq!(
        read(&home),
        home.join(".fogon/brasa/memory.db").to_str().unwrap()
    );

    let config = home.join("factory.yaml");
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap(), "permissions"])
        .args(&args)
        .env("HOME", &home)
        .env("MULTICA_API_TOKEN", "t")
        .env("FOGON_MEMORY_PATH", &from_env)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(read(&home), from_env.to_str().unwrap());

    args.extend(["--memory", from_flag.to_str().unwrap()]);
    let run = with_factory(&home, &agents, &args);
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
    let agents = agent_yaml("dev", "developer");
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
        let run = with_factory(&home, &agents, &args);
        assert_eq!(run.code, Some(1), "{chosen}");
        assert!(run.stderr.contains("outside"), "{chosen}: {}", run.stderr);
        assert!(!dir.exists(), "{chosen}");
    }
}

#[test]
fn a_role_with_two_agents_fails_install_naming_them() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let agents = agent_yaml("dev-a", "developer") + &agent_yaml("dev-b", "developer");
    let dir = home.join("out");
    let mut args = install_args(&guard);
    args.extend(["--dir", dir.to_str().unwrap()]);
    let run = with_factory(&home, &agents, &args);
    assert_eq!(run.code, Some(1));
    assert!(
        run.stderr.contains("developer") && run.stderr.contains("dev-a, dev-b"),
        "{}",
        run.stderr
    );
    assert!(!dir.exists());
}

/// FOGO-79: the guard as the hook runs it, with the policy `install` wrote, refuses
/// `multica agent update` for every role and still lets a comment through.
#[test]
fn the_installed_guard_refuses_multica_agent_update_for_every_role() {
    use std::io::Write;
    use std::process::Stdio;

    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let run = fogon(&["permissions", "install", "--guard", &guard], Some(&home));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let dir = home.join(".fogon");
    let hook = |role: &str, command: &str| {
        let policy = dir.join(format!("roles/{role}/policy.json"));
        let event = serde_json::json!({
            "tool_name": "Bash", "tool_input": {"command": command}, "cwd": &home,
        });
        let mut child = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .args(["guard", "--policy"])
            .arg(policy)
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
    for role in ["chief-of-staff", "architect", "developer", "devops", "ciso"] {
        let (code, stderr) = hook(
            role,
            "multica agent update ID --mcp-config-file /tmp/x.json",
        );
        assert_eq!(code, Some(2), "{role}");
        assert!(
            stderr.contains(&format!(
                "fogon policy ({role}): multica subcommand not allowed for this role: agent update"
            )),
            "{role}: {stderr}"
        );
        let (code, stderr) = hook(role, "multica issue comment add X --content-file f");
        assert_eq!(code, Some(0), "{role}: {stderr}");
    }
}

/// D68: the roles' sandbox lets `multica` reach the factory's orchestrator, and nothing else of
/// the factory file.
#[test]
fn the_sandbox_allows_the_factory_orchestrator_host() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let agents = agent_yaml("dev", "developer");
    let run = with_factory(&home, &agents, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    let text =
        fs::read_to_string(home.join(".fogon/roles/developer/claude/settings.json")).unwrap();
    let settings: serde_json::Value = serde_json::from_str(&text).unwrap();
    let domains = settings["sandbox"]["network"]["allowedDomains"]
        .as_array()
        .unwrap();
    assert!(
        domains.contains(&serde_json::json!("multica.example.com")),
        "{domains:?}"
    );
    let check = with_factory(&home, &agents, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

/// D70: every role's settings clone each project's home repository before a turn; other repos
/// of a project are not cloned.
#[test]
fn the_clone_hook_carries_the_home_repository_of_each_project() {
    let extra = concat!(
        "providers: [claude-code]\n",
        "runtimes:\n  - name: local\n    type: host\n    machine: m1\n",
        "agents:\n  - name: dev\n    role: developer\n    provider: claude-code\n    runtime: local\n",
        "  - name: ops\n    role: devops\n    provider: claude-code\n    runtime: local\n",
        "projects:\n  - name: kitchen\n    integration_gate: devops\n    repos:\n",
        "      - url: https://github.com/example/kitchen\n        home: true\n",
        "      - url: https://github.com/example/docs\n",
        "    team:\n      - dev\n      - ops\n",
    );
    let Some(text) = settings_with_factory(extra) else {
        return;
    };
    let settings: serde_json::Value = serde_json::from_str(&text).unwrap();
    let command = settings["hooks"]["UserPromptSubmit"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        command.ends_with(" prepare-run --repo 'https://github.com/example/kitchen'"),
        "{command}"
    );
}

/// Runs `install` with a factory file holding `extra` and the given extra arguments.
fn install_with_factory(extra: &str, flags: &[&str]) -> Option<(Run, PathBuf)> {
    let (tmp, home, guard) = setup()?;
    let config = home.join("factory.yaml");
    fs::write(
        &config,
        format!(
            "orchestrator:\n  type: multica\n  url: https://multica.example.com\n  workspace: ws\n{extra}"
        ),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap()])
        .args(["permissions", "install", "--guard", &guard])
        .args(["--mcp-server", MCP_SERVER])
        .args(flags)
        .env_remove("FOGON_MEMORY_PATH")
        .env("HOME", &home)
        .output()
        .unwrap();
    let run = Run {
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    };
    std::mem::forget(tmp); // the caller reads the files; the OS cleans the temporary directory
    Some((run, home))
}

fn developer_policy(home: &Path) -> String {
    fs::read_to_string(home.join(".fogon/roles/developer/policy.json")).unwrap()
}

#[test]
fn install_takes_stack_commands_from_the_factory_and_the_flag_wins() {
    if let Some((run, home)) = install_with_factory("stack_commands:\n  - cargo\n  - make\n", &[]) {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let policy = developer_policy(&home);
        assert!(
            policy.contains("\"cargo\"") && policy.contains("\"make\""),
            "{policy}"
        );
        assert!(
            run.stdout.contains("stack commands (factory): cargo,make"),
            "{}",
            run.stdout
        );
        assert!(run.stdout.contains("factory file: "), "{}", run.stdout);
    }
    if let Some((run, home)) = install_with_factory(
        "stack_commands:\n  - cargo\n",
        &["--stack-commands", "node"],
    ) {
        assert_eq!(run.code, Some(0), "{}", run.stderr);
        let policy = developer_policy(&home);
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
    if let Some((run, home)) = install_with_factory("stack_commands:\n  - sudo\n", &[]) {
        assert_eq!(run.code, Some(1), "{}", run.stdout);
        assert!(run.stderr.contains("stack_commands[0]"), "{}", run.stderr);
        assert!(run.stderr.contains("error"), "{}", run.stderr);
        assert!(!home.join(".fogon/permissions.json").exists());
        assert!(!home.join(".fogon/roles").exists());
    }
}

/// A factory file with a `ci` project (the default gate) and its agents.
const CI_FACTORY: &str = concat!(
    "providers: [claude-code]\n",
    "runtimes:\n  - name: local\n    type: host\n    machine: m1\n",
    "agents:\n",
    "  - name: cos\n    role: chief-of-staff\n    provider: claude-code\n    runtime: local\n",
    "  - name: gate\n    role: ci-gate\n    provider: claude-code\n    runtime: local\n",
    "projects:\n  - name: kitchen\n    repos:\n",
    "      - url: https://github.com/example/kitchen\n        home: true\n",
    "    team:\n      - cos\n      - gate\n",
);

/// AC30: the install of the `ci-gate` role needs `gh` and the ids `fogon sync` recorded, and says
/// what is missing; nothing is written.
#[test]
fn a_ci_project_needs_gh_and_a_synced_state_to_install() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let config = home.join("factory.yaml");
    fs::write(
        &config,
        format!(
            "orchestrator:\n  type: multica\n  url: https://multica.example.com\n  token: ${{MULTICA_API_TOKEN}}\n  workspace: ws\n{CI_FACTORY}"
        ),
    )
    .unwrap();
    let run = |path: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
            .args(["--config", config.to_str().unwrap()])
            .args(["permissions", "install", "--guard", &guard])
            .args(["--mcp-server", MCP_SERVER])
            .env_remove("FOGON_MEMORY_PATH")
            .env("HOME", &home)
            .env("PATH", path)
            .env("MULTICA_API_TOKEN", "t")
            .output()
            .unwrap();
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stderr).into_owned(),
        )
    };
    let (code, stderr) = run(home.to_str().unwrap());
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("gh was not found on PATH"), "{stderr}");

    let (code, stderr) = run("/usr/bin:/bin");
    if stderr.contains("gh was not found") {
        println!("skipped: no gh on this machine's PATH");
        return;
    }
    assert_eq!(code, Some(1), "{stderr}");
    assert!(stderr.contains("run fogon sync first"), "{stderr}");
    assert!(!home.join(".fogon/roles/ci-gate").exists());
}

/// The `ci-gate` ids come from the state `--state` names, never from the default one (D82: the
/// sandboxes install from a copy of the state).
#[test]
fn the_ci_gate_ids_come_from_the_state_the_flag_names() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let config = home.join("factory.yaml");
    fs::write(
        &config,
        format!(
            "orchestrator:\n  type: multica\n  url: https://multica.example.com\n  token: ${{MULTICA_API_TOKEN}}\n  workspace: ws\n{CI_FACTORY}"
        ),
    )
    .unwrap();
    let named = home.join("copy").join("state.db");
    fs::create_dir_all(named.parent().unwrap()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_fogon"))
        .args(["--config", config.to_str().unwrap()])
        .args(["--state", named.to_str().unwrap()])
        .args(["permissions", "install", "--guard", &guard])
        .args(["--mcp-server", MCP_SERVER])
        .env_remove("FOGON_MEMORY_PATH")
        .env_remove("FOGON_STATE_PATH")
        .env("HOME", &home)
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("MULTICA_API_TOKEN", "t")
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("gh was not found") {
        println!("skipped: no gh on this machine's PATH");
        return;
    }
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains("run fogon sync first"), "{stderr}");
    assert!(named.exists(), "the named state was not used");
    assert!(
        !home.join(".fogon/state.db").exists(),
        "the default state was used"
    );
}

/// D82: `--no-os-sandbox` turns Claude Code's OS sandbox off for every role, the manifest records
/// it and `check` finds no drift; without the flag the sandbox stays on and the manifest has no
/// new key (installs before D82 keep checking clean).
#[test]
fn no_os_sandbox_turns_the_os_sandbox_off_and_check_agrees() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let agents = agent_yaml("dev", "developer");
    let settings = |home: &Path| -> serde_json::Value {
        serde_json::from_str(
            &fs::read_to_string(home.join(".fogon/roles/developer/claude/settings.json")).unwrap(),
        )
        .unwrap()
    };
    let manifest = |home: &Path| fs::read_to_string(home.join(".fogon/permissions.json")).unwrap();

    let run = with_factory(&home, &agents, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert_eq!(settings(&home)["sandbox"]["enabled"], true);
    assert_eq!(settings(&home)["sandbox"]["failIfUnavailable"], true);
    assert!(!manifest(&home).contains("os_sandbox"));

    let mut off = install_args(&guard);
    off.push("--no-os-sandbox");
    let run = with_factory(&home, &agents, &off);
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
    let check = with_factory(&home, &agents, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

/// D83: `--open-commands` writes `open_commands` into every role's policy, the manifest records
/// it and `check` finds no drift; without the flag neither the policy nor the manifest has the
/// key, so installs before D83 keep checking clean.
#[test]
fn open_commands_opens_every_role_policy_and_check_agrees() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let agents = agent_yaml("dev", "developer");
    let policy =
        |home: &Path| fs::read_to_string(home.join(".fogon/roles/developer/policy.json")).unwrap();
    let manifest = |home: &Path| fs::read_to_string(home.join(".fogon/permissions.json")).unwrap();

    let run = with_factory(&home, &agents, &install_args(&guard));
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        !policy(&home).contains("open_commands"),
        "{}",
        policy(&home)
    );
    assert!(!manifest(&home).contains("open_commands"));

    let mut open = install_args(&guard);
    open.push("--open-commands");
    let run = with_factory(&home, &agents, &open);
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        policy(&home).contains("\"open_commands\": true"),
        "{}",
        policy(&home)
    );
    assert!(manifest(&home).contains("\"open_commands\": true"));
    let check = with_factory(&home, &agents, &["check"]);
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}

/// FOGO-178: without a synced state the install goes on with the transition rule off and says so;
/// the policies carry no `workflow` block.
#[test]
fn without_a_synced_state_the_transition_rule_stays_off_with_a_warning() {
    let extra = concat!(
        "providers: [claude-code]\n",
        "runtimes:\n  - name: local\n    type: host\n    machine: m1\n",
        "agents:\n  - name: dev\n    role: developer\n    provider: claude-code\n    runtime: local\n",
        "  - name: ops\n    role: devops\n    provider: claude-code\n    runtime: local\n",
        "projects:\n  - name: kitchen\n    integration_gate: devops\n    repos:\n",
        "      - url: https://github.com/example/kitchen\n        home: true\n",
        "    team:\n      - dev\n      - ops\n",
    );
    let Some((run, home)) = install_with_factory(extra, &[]) else {
        return;
    };
    assert_eq!(run.code, Some(0), "{}", run.stderr);
    assert!(
        run.stderr.contains("transition rule is off") && run.stderr.contains("fogon sync"),
        "{}",
        run.stderr
    );
    assert!(!developer_policy(&home).contains("\"workflow\""));
}

#[test]
fn install_puts_the_skills_next_to_each_roles_settings_and_is_idempotent() {
    let Some((_tmp, home, guard)) = setup() else {
        return;
    };
    let args = ["permissions", "install", "--guard", &guard];
    let first = fogon(&args, Some(&home));
    assert_eq!(first.code, Some(0), "{}", first.stderr);
    let dir = home.join(".fogon");
    for role in [
        "chief-of-staff",
        "architect",
        "developer",
        "devops",
        "ciso",
        "qa",
    ] {
        for skill in [
            "security",
            "architecture",
            "infra",
            "frontend",
            "backend",
            "qa",
        ] {
            let file = dir.join(format!("roles/{role}/claude/skills/{skill}/SKILL.md"));
            let text = fs::read_to_string(&file).unwrap();
            assert!(
                text.starts_with(&format!("---\nname: {skill}\n")),
                "{}",
                file.display()
            );
        }
    }
    // The mechanical gate has no model to load a skill.
    assert!(!dir.join("roles/ci-gate/claude/skills").exists());
    assert!(
        first.stdout.contains("skills/security/SKILL.md"),
        "{}",
        first.stdout
    );
    let second = fogon(&args, Some(&home));
    assert_eq!(second.code, Some(0), "{}", second.stderr);
    let check = fogon(&["permissions", "check"], Some(&home));
    assert_eq!(check.code, Some(0), "{}", check.stderr);
}
