//! Install and check on temporary directories (AC 8–14). Never touches a real home directory.

// Test code may panic; the skip reason is printed on purpose (the spec asks for it).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use fogon_claude_code::FsPermissionsInstaller;
use fogon_core::factory::application::{
    Drift, InstallOptions, McpSettings, PermissionsInstaller, ProjectAgent, agent_policy,
    check_permissions, install_permissions,
};
use fogon_core::factory::domain::StackCommands;
use serde_json::Value;

/// The project agents of the default install: one station each, named after its project.
const STATIONS: [&str; 2] = ["shop", "blog"];

struct Setup {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    dir: PathBuf,
    guard: PathBuf,
}

/// A temporary root and a root-owned guard; `None` (with a printed reason) when run as root.
fn setup() -> Option<Setup> {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    if fs::metadata(&root).unwrap().uid() == 0 {
        println!("skipped: running as root, the guard would count as owned by the installer");
        return None;
    }
    Some(Setup {
        dir: root.join("fogon-home"),
        guard: Path::new("/bin/ls").canonicalize().unwrap(),
        root,
        _tmp: tmp,
    })
}

impl Setup {
    fn options(&self) -> InstallOptions {
        InstallOptions {
            project_agents: STATIONS
                .map(|station| ProjectAgent {
                    station: station.to_owned(),
                    repos: Vec::new(),
                    limits: None,
                })
                .to_vec(),
            os_sandbox: true,
            open_commands: false,
            dir: self.dir.clone(),
            guard: self.guard.clone(),
            stack_commands: StackCommands::new(vec!["node".to_owned(), "npm".to_owned()]),
            allow_group_writable_guard: false,
            attribution: true,
            mcp: None,
            orchestrator_host: None,
            allow: std::collections::BTreeMap::new(),
        }
    }

    /// The options with the memory server for the project agents.
    fn with_mcp(&self) -> InstallOptions {
        InstallOptions {
            mcp: Some(McpSettings {
                projects: STATIONS
                    .map(|station| (station.to_owned(), station.to_owned()))
                    .into(),
                server: self.guard.clone(),
                memory: self.root.join("home/.fogon/brasa/memory.db"),
                state: self.root.join("home/.fogon/state.db"),
            }),
            ..self.options()
        }
    }

    fn check(&self) -> Vec<String> {
        check_permissions(&FsPermissionsInstaller, &self.dir)
            .unwrap()
            .into_iter()
            .map(|Drift(line)| line)
            .collect()
    }

    fn file(&self, relative: &str) -> PathBuf {
        self.dir.join(relative)
    }
}

fn install(options: &InstallOptions) -> Result<(), String> {
    install_permissions(&FsPermissionsInstaller, options)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

/// The policies an install of `options` builds, one per project agent.
fn policies(options: &InstallOptions) -> Vec<fogon_core::factory::application::AgentPolicy> {
    options
        .project_agents
        .iter()
        .map(|agent| agent_policy(&agent.station, &options.stack_commands))
        .collect()
}

/// The options with `repos` for the agent of `shop`.
fn with_repos(options: InstallOptions, repos: &[&str]) -> InstallOptions {
    let mut options = options;
    options.project_agents[0].repos = repos.iter().map(|r| (*r).to_owned()).collect();
    options
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o777
}

fn json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn files_under(path: &Path, found: &mut Vec<String>, base: &Path) {
    for entry in fs::read_dir(path).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_under(&path, found, base);
        } else {
            found.push(path.strip_prefix(base).unwrap().display().to_string());
        }
    }
}

#[test]
fn install_writes_exactly_the_files_of_the_layout_with_private_modes() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();

    let mut found = Vec::new();
    files_under(&s.dir, &mut found, &s.dir);
    found.sort();
    let mut expected = vec!["permissions.json".to_owned()];
    for station in STATIONS {
        expected.push(format!("stations/{station}/claude/settings.json"));
        expected.push(format!("stations/{station}/policy.json"));
    }
    expected.sort();
    assert_eq!(found, expected);

    assert_eq!(mode(&s.dir), 0o700);
    assert_eq!(mode(&s.file("stations")), 0o700);
    assert_eq!(mode(&s.file("permissions.json")), 0o600);
    // QA's socket directory exists, private to the installing user, before any run (ADR 0016).
    assert_eq!(mode(&s.file("run")), 0o700);
    assert_eq!(mode(&s.file("run/qa-sockets")), 0o700);
    for station in STATIONS {
        assert_eq!(mode(&s.file(&format!("stations/{station}"))), 0o700);
        assert_eq!(mode(&s.file(&format!("stations/{station}/claude"))), 0o700);
        assert_eq!(
            mode(&s.file(&format!("stations/{station}/policy.json"))),
            0o600
        );
        let settings = s.file(&format!("stations/{station}/claude/settings.json"));
        assert_eq!(mode(&settings), 0o600);
        let value = json(&settings);
        let deny: Vec<&str> = value["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| rule.as_str().unwrap())
            .collect();
        assert!(deny.contains(&"Bash(sudo:*)"), "{station}");
        assert_eq!(
            value["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            format!(
                "{} guard --policy {}/stations/{station}/policy.json",
                s.guard.display(),
                s.dir.display()
            )
        );
    }
    let developer = json(&s.file("stations/shop/claude/settings.json"));
    let deny = developer["permissions"]["deny"].as_array().unwrap();
    for rule in [
        "Edit(*/package.json)",
        "Edit(*/Makefile)",
        "Edit(*/.github/**)",
        "Edit(*/apps/desktop/src-tauri/deny.toml)",
    ] {
        assert!(deny.contains(&Value::from(rule)), "{rule}");
    }
    for rule in deny.iter().filter_map(Value::as_str) {
        if rule.starts_with("Edit(") || rule.starts_with("Write(") {
            let arg = rule.split_once('(').unwrap().1;
            assert!(arg.starts_with("*/"), "{rule}");
        }
    }
}

#[test]
fn deny_list_keeps_the_order_of_the_old_builder() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let dir = s.dir.display();
    for id in STATIONS {
        let permissions = agent_policy(id, &StackCommands::new(Vec::new()));
        let mut expected: Vec<String> = vec![
            "Bash(sudo:*)".into(),
            "Bash(gh pr merge:*)".into(),
            "Bash(git push --force:*)".into(),
            format!("Read(/{dir}/claude-oauth-token)"),
            format!("Read(/{dir}/github-token)"),
            "Read(~/.multica/**)".into(),
            "Read(~/.ssh/**)".into(),
        ];
        for glob in &permissions.deny_write {
            expected.push(format!("Edit(*/{glob})"));
            expected.push(format!("Write(*/{glob})"));
        }
        if !permissions.network {
            expected.push("WebFetch".into());
            expected.push("WebSearch".into());
        }
        let settings = json(&s.file(&format!("stations/{id}/claude/settings.json")));
        let deny: Vec<String> = settings["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| rule.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(deny, expected, "{id}");
        let policy = json(&s.file(&format!("stations/{id}/policy.json")));
        assert_eq!(policy["station"], id);
        assert_eq!(policy["network"], permissions.network);
        assert_eq!(policy["deny_write"], Value::from(permissions.deny_write));
    }
}

#[test]
fn policy_commands_are_the_header_followed_by_the_stack_commands() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let mut expected = agent_policy("shop", &StackCommands::new(Vec::new())).commands;
    expected.extend(["node".to_owned(), "npm".to_owned()]);
    assert_eq!(
        json(&s.file("stations/shop/policy.json"))["commands"],
        Value::from(expected)
    );
}

#[test]
fn installing_twice_gives_identical_files() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let first: Vec<_> = STATIONS
        .iter()
        .map(|station| {
            fs::read(s.file(&format!("stations/{station}/claude/settings.json"))).unwrap()
        })
        .collect();
    let manifest = fs::read(s.file("permissions.json")).unwrap();
    install(&s.options()).unwrap();
    for (station, before) in STATIONS.iter().zip(first) {
        let after = fs::read(s.file(&format!("stations/{station}/claude/settings.json"))).unwrap();
        assert_eq!(before, after);
    }
    assert_eq!(manifest, fs::read(s.file("permissions.json")).unwrap());
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn install_refuses_unsuitable_paths_and_writes_nothing() {
    let Some(s) = setup() else { return };
    let with = |dir: &str, guard: &Path| InstallOptions {
        dir: PathBuf::from(dir),
        guard: guard.to_path_buf(),
        ..s.options()
    };
    let spaced = s.root.join("a b");
    let cases = [
        ("relative dir", with("relative/dir", &s.guard), "absolute"),
        (
            "relative guard",
            InstallOptions {
                guard: PathBuf::from("bin/ls"),
                ..s.options()
            },
            "absolute",
        ),
        (
            "dir with a space",
            with(spaced.to_str().unwrap(), &s.guard),
            "need quoting",
        ),
        (
            "dir with a quote",
            with("/tmp/x'y", &s.guard),
            "need quoting",
        ),
        ("dotdot", with("/tmp/x/../y", &s.guard), "not normalized"),
        (
            "guard with a semicolon",
            InstallOptions {
                guard: PathBuf::from("/bin/ls;id"),
                ..s.options()
            },
            "need quoting",
        ),
        (
            "guard owned by the installing user",
            InstallOptions {
                guard: std::env::current_exe().unwrap().canonicalize().unwrap(),
                ..s.options()
            },
            "unsafe guard",
        ),
    ];
    for (name, options, reason) in cases {
        let error = install(&options).unwrap_err();
        assert!(error.contains(reason), "{name}: {error}");
        assert!(!s.dir.exists(), "{name} left {}", s.dir.display());
        assert!(!spaced.exists(), "{name}");
    }
}

#[test]
fn install_refuses_a_symlink_in_the_write_path() {
    let Some(s) = setup() else { return };
    let elsewhere = s.root.join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    fs::create_dir_all(&s.dir).unwrap();
    symlink(&elsewhere, s.file("stations")).unwrap();
    let error = install(&s.options()).unwrap_err();
    assert!(
        error.contains("refusing to write through a symlink"),
        "{error}"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(!s.file("permissions.json").exists());

    fs::remove_file(s.file("stations")).unwrap();
    fs::remove_dir(&s.dir).unwrap();
    symlink(&elsewhere, &s.dir).unwrap();
    let error = install(&s.options()).unwrap_err();
    assert!(
        error.contains("refusing to write through a symlink"),
        "{error}"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
}

#[test]
fn install_refuses_a_file_where_the_directory_goes() {
    let Some(s) = setup() else { return };
    fs::write(&s.dir, "x").unwrap();
    assert!(
        install(&s.options())
            .unwrap_err()
            .contains("must be a directory")
    );
    assert_eq!(fs::read_to_string(&s.dir).unwrap(), "x");
}

#[test]
fn install_tightens_a_token_and_keeps_other_files() {
    let Some(s) = setup() else { return };
    fs::create_dir_all(s.file("stations/shop/claude")).unwrap();
    let token = s.file("claude-oauth-token");
    fs::write(&token, "secret").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
    let session = s.file("stations/shop/claude/session.json");
    fs::write(&session, "{}").unwrap();
    fs::set_permissions(&session, fs::Permissions::from_mode(0o664)).unwrap();
    fs::set_permissions(&s.dir, fs::Permissions::from_mode(0o755)).unwrap();

    install(&s.options()).unwrap();

    assert_eq!(fs::read_to_string(&token).unwrap(), "secret");
    assert_eq!(mode(&token), 0o600);
    assert_eq!(fs::read_to_string(&session).unwrap(), "{}");
    assert_eq!(mode(&session), 0o600);
    assert_eq!(mode(&s.dir), 0o700);
}

/// AC15 and D91: the `qa` policy writes anywhere in the run directory (the sandbox is the
/// boundary), runs `fogon qa run` and no extra command, and has the network off; `check` finds no
/// drift right after.
#[test]
fn the_project_agent_policy_is_the_one_of_the_spec() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let policy = json(&s.file("stations/shop/policy.json"));
    assert_eq!(policy["station"], "shop");
    assert_eq!(policy["write"], serde_json::json!(["**"]));
    let denied = policy["deny_write"].as_array().unwrap();
    for control in [".github/**", "Makefile", ".cargo/**", ".fogon/scope.md"] {
        assert!(denied.contains(&Value::from(control)), "{control}");
    }
    assert_eq!(
        policy["commands"],
        serde_json::json!([
            "multica",
            "git",
            "gh",
            "docker",
            "make",
            "fogon qa run",
            "fogon check",
            "node",
            "npm"
        ])
    );
    assert_eq!(policy["network"], false);
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn check_reports_each_kind_of_drift() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    assert_eq!(s.check(), Vec::<String>::new());

    let policy = s.file("stations/blog/policy.json");
    let original = fs::read(&policy).unwrap();
    fs::write(&policy, "{}").unwrap();
    assert_eq!(s.check(), [format!("differs {}", policy.display())]);
    fs::write(&policy, original).unwrap();
    fs::set_permissions(&policy, fs::Permissions::from_mode(0o600)).unwrap();

    let settings = s.file("stations/shop/claude/settings.json");
    let saved = fs::read(&settings).unwrap();
    fs::remove_file(&settings).unwrap();
    assert_eq!(s.check(), [format!("missing {}", settings.display())]);
    fs::write(&settings, saved).unwrap();
    fs::set_permissions(&settings, fs::Permissions::from_mode(0o600)).unwrap();

    fs::set_permissions(&policy, fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(
        s.check(),
        [format!("mode {}: 0644, expected 0600", policy.display())]
    );
    fs::set_permissions(&policy, fs::Permissions::from_mode(0o600)).unwrap();

    let claude = s.file("stations/blog/claude");
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(
        s.check(),
        [format!("mode {}: 0755, expected 0700", claude.display())]
    );
    fs::set_permissions(&claude, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn check_reports_a_manifest_that_is_missing_or_of_another_format() {
    let Some(s) = setup() else { return };
    assert_eq!(
        s.check(),
        [format!(
            "manifest: missing {}",
            s.file("permissions.json").display()
        )]
    );
    install(&s.options()).unwrap();
    let manifest = s.file("permissions.json");
    let original = fs::read_to_string(&manifest).unwrap();

    fs::write(
        &manifest,
        original.replace("\"format\": 2", "\"format\": 9"),
    )
    .unwrap();
    assert_eq!(s.check(), ["manifest: unknown format 9"]);
    fs::write(&manifest, "not json").unwrap();
    assert_eq!(
        s.check(),
        [format!("manifest: unreadable {}", manifest.display())]
    );
    fs::remove_file(&manifest).unwrap();
    assert_eq!(s.check().len(), 1);
    assert!(s.check()[0].starts_with("manifest: missing"));
}

#[test]
fn check_reports_a_changed_station_list_and_an_unsafe_guard() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let manifest = s.file("permissions.json");
    let original = fs::read_to_string(&manifest).unwrap();

    fs::write(&manifest, original.replacen("\"blog\"", "\"extra\"", 1)).unwrap();
    let problems = s.check();
    assert_eq!(problems.len(), 1);
    assert!(
        problems[0].starts_with("stations: installed "),
        "{problems:?}"
    );
    assert!(problems[0].ends_with("expected shop,blog"));

    // A recorded guard that the installing user owns is unsafe (the test binary itself).
    let own = std::env::current_exe().unwrap().canonicalize().unwrap();
    let own_manifest = original.replace(s.guard.to_str().unwrap(), own.to_str().unwrap());
    fs::write(&manifest, own_manifest).unwrap();
    let problems = s.check();
    assert!(
        problems
            .iter()
            .any(|p| p.starts_with("unsafe guard ") && p.contains("owned by")),
        "{problems:?}"
    );
}

#[test]
fn the_group_writable_flag_is_recorded_and_honored_by_check() {
    let Some(s) = setup() else { return };
    let options = InstallOptions {
        allow_group_writable_guard: true,
        ..s.options()
    };
    install(&options).unwrap();
    let manifest = json(&s.file("permissions.json"));
    assert_eq!(manifest["allow_group_writable_guard"], true);
    assert_eq!(
        manifest["stack_commands"],
        serde_json::json!(["node", "npm"])
    );
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn attribution_on_writes_the_fixed_fogon_texts_in_every_role() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    for station in STATIONS {
        let settings = json(&s.file(&format!("stations/{station}/claude/settings.json")));
        assert_eq!(
            settings["attribution"],
            serde_json::json!({
                "commit": "Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>\nCo-Authored-By: Claude <noreply@anthropic.com>",
                "pr": "Built with [Fogón](https://fogon.dev) · 🤖 Generated with [Claude Code](https://claude.com/claude-code)",
            }),
            "{station}"
        );
    }
    assert_eq!(json(&s.file("permissions.json"))["attribution"], true);
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn attribution_off_leaves_no_fogon_attribution_and_check_honors_it() {
    let Some(s) = setup() else { return };
    let options = InstallOptions {
        attribution: false,
        ..s.options()
    };
    install(&options).unwrap();
    for station in STATIONS {
        let text = fs::read_to_string(s.file(&format!("stations/{station}/claude/settings.json")))
            .unwrap();
        assert!(!text.contains("attribution"), "{station}");
        assert!(!text.contains("fogondev-agent"), "{station}");
        assert!(!text.contains("fogon.dev"), "{station}");
    }
    assert_eq!(json(&s.file("permissions.json"))["attribution"], false);
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn the_crate_spawns_no_process() {
    fn scan(dir: &Path, hits: &mut Vec<String>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                scan(&path, hits);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                let text = fs::read_to_string(&path).unwrap();
                for needle in ["std::process", "Command::new", "use std::process"] {
                    if text.contains(needle) {
                        hits.push(format!("{}: {needle}", path.display()));
                    }
                }
            }
        }
    }
    let mut hits = Vec::new();
    scan(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut hits,
    );
    assert!(hits.is_empty(), "{hits:?}");
}

#[test]
fn install_writes_an_mcp_json_for_each_station_with_a_project() {
    let Some(s) = setup() else { return };
    let options = s.with_mcp();
    install(&options).unwrap();

    let path = s.file("stations/shop/mcp.json");
    assert_eq!(mode(&path), 0o600);
    let value = json(&path);
    let server = &value["mcpServers"]["fogon-memory"];
    assert_eq!(server["command"], s.guard.to_str().unwrap());
    let db = s.root.join("home/.fogon/brasa/memory.db");
    // No agent policy reads outside text, so no `--network` (D67).
    assert_eq!(
        server["args"],
        serde_json::json!([
            "serve",
            "--project",
            "shop",
            "--agent",
            "shop",
            "--db",
            db.to_str().unwrap(),
            "--budget",
            "8000",
            "--state-db",
            s.root.join("home/.fogon/state.db").to_str().unwrap()
        ])
    );
    // A station with no project in the memory settings gets no file.
    let Some(partial) = setup() else { return };
    let mut options = partial.with_mcp();
    options.mcp.as_mut().unwrap().projects.remove("blog");
    install(&options).unwrap();
    assert!(!partial.file("stations/blog/mcp.json").exists());
    assert!(partial.file("stations/shop/mcp.json").exists());
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn check_reports_a_missing_or_changed_mcp_json() {
    let Some(s) = setup() else { return };
    install(&s.with_mcp()).unwrap();
    let path = s.file("stations/shop/mcp.json");

    let original = fs::read(&path).unwrap();
    fs::write(&path, "{}").unwrap();
    assert_eq!(s.check(), [format!("differs {}", path.display())]);
    fs::write(&path, original).unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
    assert_eq!(s.check(), Vec::<String>::new());

    fs::remove_file(&path).unwrap();
    assert_eq!(s.check(), [format!("missing {}", path.display())]);
}

#[test]
fn install_refuses_an_mcp_server_or_memory_path_that_needs_quoting() {
    let Some(s) = setup() else { return };
    let mut options = s.with_mcp();
    options.mcp.as_mut().unwrap().memory = s.root.join("a b");
    let error = install(&options).unwrap_err();
    assert!(error.contains("need quoting"), "{error}");
    assert!(!s.dir.exists());
}

/// FOGO-79: `policy.json` carries the agent's `multica` list, and `settings.json` pins git.
#[test]
fn policy_has_the_multica_list_and_settings_pin_the_git_configuration() {
    let Some(setup) = setup() else { return };
    install(&setup.options()).unwrap();
    for station in STATIONS {
        let policy = json(&setup.file(&format!("stations/{station}/policy.json")));
        let listed = agent_policy(station, &StackCommands::new(Vec::new())).multica;
        assert_eq!(policy["multica"], serde_json::json!(listed), "{station}");
        let text =
            fs::read_to_string(setup.file(&format!("stations/{station}/policy.json"))).unwrap();
        assert!(text.find("\"commands\"") < text.find("\"multica\""));
        // No `git_scope` and no `gh` list: the project agent opens its own pull requests.
        assert!(
            policy.get("git_scope").is_none() && policy.get("gh").is_none(),
            "{station}"
        );
        let settings = json(&setup.file(&format!("stations/{station}/claude/settings.json")));
        assert_eq!(
            settings["env"],
            serde_json::json!({
                "GIT_CONFIG_COUNT": "4",
                "GIT_CONFIG_KEY_0": "safe.bareRepository", "GIT_CONFIG_VALUE_0": "explicit",
                "GIT_CONFIG_KEY_1": "core.fsmonitor", "GIT_CONFIG_VALUE_1": "false",
                "GIT_CONFIG_KEY_2": "protocol.ext.allow", "GIT_CONFIG_VALUE_2": "never",
                "GIT_CONFIG_KEY_3": "core.pager", "GIT_CONFIG_VALUE_3": "cat",
            }),
            "{station}"
        );
    }
}

/// D68 (security review G1 and H3 on FOGO-116): every agent's Bash, `multica` included, runs in Claude
/// Code's OS sandbox, so the code an agent runs (`make test`, a pull request's build) cannot reach
/// Brasa's database or Multica's task file, and cannot step out of the sandbox.
#[test]
fn every_agent_runs_bash_in_the_os_sandbox() {
    let Some(setup) = setup() else { return };
    let options = InstallOptions {
        orchestrator_host: Some("multica.example".to_owned()),
        ..setup.options()
    };
    install(&options).unwrap();
    for station in STATIONS {
        let settings = json(&setup.file(&format!("stations/{station}/claude/settings.json")));
        let sandbox = &settings["sandbox"];
        assert_eq!(sandbox["enabled"], true, "{station}");
        assert_eq!(sandbox["failIfUnavailable"], true, "{station}");
        assert_eq!(sandbox["allowUnsandboxedCommands"], false, "{station}");
        assert!(sandbox.get("excludedCommands").is_none(), "{station}");
        let deny_read = sandbox["filesystem"]["denyRead"].as_array().unwrap();
        for path in [
            "~/.fogon/brasa",
            "~/.fogon/fogond",
            "~/.fogon/fogond.json",
            "~/.multica",
            "~/.ssh",
        ] {
            assert!(deny_read.contains(&Value::from(path)), "{station}: {path}");
        }
        let write = sandbox["filesystem"]["allowWrite"].as_array().unwrap();
        // An agent writes under `~/.fogon` only in the QA socket directory (ADR 0016).
        let under_fogon: Vec<&str> = write
            .iter()
            .map(|p| p.as_str().unwrap())
            .filter(|p| p.starts_with("~/.fogon"))
            .collect();
        assert_eq!(under_fogon, ["~/.fogon/run/qa-sockets"], "{station}");
        let network = &sandbox["network"];
        assert_eq!(network["strictAllowlist"], true, "{station}");
        let domains = network["allowedDomains"].as_array().unwrap();
        assert!(domains.contains(&Value::from("github.com")), "{station}");
        // CI logs, so an agent can read why a check failed.
        assert!(
            domains.contains(&Value::from(
                "results-receiver.actions.githubusercontent.com"
            )),
            "{station}"
        );
        assert!(
            domains.contains(&Value::from("multica.example")),
            "{station}"
        );
        let lookups = network["allowMachLookup"].as_array().unwrap();
        assert!(lookups.contains(&Value::from("com.apple.trustd.agent")));
        // The project agent runs docker and the QA emulators: both sockets, and no other.
        let sockets = serde_json::json!([
            "~/.fogon/run/sccache.sock",
            "~/.colima/default/docker.sock",
            "~/.fogon/run/qa-sockets"
        ]);
        assert_eq!(network["allowUnixSockets"], sockets, "{station}");
    }
    assert_eq!(setup.check(), Vec::<String>::new());
}

#[test]
fn without_an_orchestrator_host_only_the_fixed_domains_are_allowed() {
    let Some(setup) = setup() else { return };
    install(&setup.options()).unwrap();
    let settings = json(&setup.file("stations/shop/claude/settings.json"));
    let domains = settings["sandbox"]["network"]["allowedDomains"]
        .as_array()
        .unwrap();
    assert!(!domains.iter().any(|d| d == "multica.example"));
    assert!(domains.contains(&Value::from("index.crates.io")));
}

/// security review E1 on FOGO-116: the roles that read outside text come from the installed policies, not
/// from a list written by hand.
#[test]
fn the_memory_server_gets_network_only_for_the_agent_whose_policy_has_it() {
    let Some(s) = setup() else { return };
    let options = s.with_mcp();
    let mut all = policies(&options);
    all[0].network = true;
    FsPermissionsInstaller.install(&all, &options).unwrap();
    let args_of = |station: &str| -> Vec<String> {
        json(&s.file(&format!("stations/{station}/mcp.json")))["mcpServers"]["fogon-memory"]["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|a| a.as_str().unwrap().to_owned())
            .collect()
    };
    assert!(args_of("shop").contains(&"--network".to_owned()));
    assert!(!args_of("blog").contains(&"--network".to_owned()));
    assert!(!args_of("shop").iter().any(|a| a.contains("role")));
}

/// D70: before every turn, outside the sandbox, `fogon prepare-run` clones the project
/// repositories the run directory lacks; without repositories there is no such hook.
#[test]
fn every_role_clones_the_project_repositories_before_each_turn() {
    let Some(setup) = setup() else { return };
    let options = with_repos(
        setup.options(),
        &[
            "https://github.com/fogondev/fogon",
            "https://github.com/fogondev/fogon.dev",
        ],
    );
    install(&options).unwrap();
    let guard = setup.guard.display();
    {
        let station = "shop";
        let settings = json(&setup.file(&format!("stations/{station}/claude/settings.json")));
        let hook = &settings["hooks"]["UserPromptSubmit"][0]["hooks"][0];
        assert_eq!(hook["type"], "command", "{station}");
        assert_eq!(
            hook["command"],
            format!(
                "{guard} prepare-run --repo 'https://github.com/fogondev/fogon' \
                 --repo 'https://github.com/fogondev/fogon.dev'"
            ),
            "{station}"
        );
        assert_eq!(hook["timeout"], 300, "{station}");
    }
    assert!(setup.check().is_empty(), "{:?}", setup.check());

    install(&setup.options()).unwrap();
    let settings = json(&setup.file("stations/shop/claude/settings.json"));
    assert!(settings["hooks"].get("UserPromptSubmit").is_none());
}

/// A repository that is not a plain `https://` URL never reaches the hook's command line.
#[test]
fn a_repository_that_is_not_a_plain_https_url_is_refused() {
    let Some(setup) = setup() else { return };
    for url in [
        "http://github.com/o/r",
        "https://github.com/o/r';touch x'",
        "https://github.com/o/$(id)",
        "https://github.com/o/r r",
    ] {
        let options = with_repos(setup.options(), &[url]);
        let refused = install(&options).unwrap_err();
        assert!(refused.contains("repository"), "{url}: {refused}");
        assert!(!setup.dir.join("permissions.json").exists(), "{url}");
    }
}

/// D64, Brasa step 3: before every turn, outside the sandbox, `fogon-mcp pack` puts the run's
/// context pack in the context of each station with an agent, within the agent's budget (ADR-001:
/// from 4 k for the Chief of Staff and DevOps to 12 k for the Architect).
#[test]
fn every_project_agent_gets_its_context_pack_before_each_turn() {
    let Some(s) = setup() else { return };
    let options = with_repos(s.with_mcp(), &["https://github.com/fogondev/fogon"]);
    install(&options).unwrap();
    let server = s.guard.display();
    let db = s.root.join("home/.fogon/brasa/memory.db");
    let db = db.display();
    for station in STATIONS {
        let settings = json(&s.file(&format!("stations/{station}/claude/settings.json")));
        let hooks = &settings["hooks"]["UserPromptSubmit"][0]["hooks"];
        let flags = format!("--project {station} --agent {station} --db {db} --budget 8000");
        let (pack, at) = if station == "shop" {
            assert!(
                hooks[0]["command"]
                    .as_str()
                    .unwrap()
                    .contains(" prepare-run "),
                "{station}"
            );
            (&hooks[1], 1)
        } else {
            (&hooks[0], 0)
        };
        assert_eq!(
            pack["command"],
            format!("{server} pack {flags}"),
            "{station}"
        );
        assert_eq!(pack["timeout"], 60, "{station}");
        assert_eq!(hooks.as_array().unwrap().len(), at + 1, "{station}");
        // D71: when a turn would end, the reflection check, with the same flags.
        let stop = &settings["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(
            stop["command"],
            format!("{server} reflected {flags}"),
            "{station}"
        );
        assert_eq!(stop["timeout"], 60, "{station}");
        // The server the agent calls ranks with the same budget.
        let args = json(&s.file(&format!("stations/{station}/mcp.json")))["mcpServers"]
            ["fogon-memory"]["args"]
            .clone();
        assert_eq!(args[8], "8000", "{station}");
    }
    assert!(s.check().is_empty(), "{:?}", s.check());

    // Without repositories the pack still arrives.
    install(&s.with_mcp()).unwrap();
    let hooks = &json(&s.file("stations/shop/claude/settings.json"))["hooks"]["UserPromptSubmit"]
        [0]["hooks"];
    assert_eq!(hooks.as_array().unwrap().len(), 1);
    assert!(hooks[0]["command"].as_str().unwrap().contains(" pack "));
}

#[test]
fn the_eval_container_render_differs_from_production_only_in_the_os_sandbox() {
    // D75: inside the eval container Claude Code's OS sandbox is off; `fogon permissions install`
    // (D68) keeps it on, and nothing else changes.
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let stack = StackCommands::new(vec!["node".to_owned(), "npm".to_owned()]);
    let policies: Vec<_> = STATIONS
        .iter()
        .map(|station| agent_policy(station, &stack))
        .collect();
    let renderer =
        fogon_claude_code::ClaudeInstallRenderer::new(policies, "/opt/fogon/bin/fogon", true);
    for station in STATIONS {
        let production =
            fs::read_to_string(s.file(&format!("stations/{station}/claude/settings.json")))
                .unwrap()
                .replace(s.dir.to_str().unwrap(), "/eval/config")
                .replace(s.guard.to_str().unwrap(), "/opt/fogon/bin/fogon");
        let mut production: Value = serde_json::from_str(&production).unwrap();
        let in_container = renderer
            .expected(station)
            .unwrap()
            .into_iter()
            .find(|(path, _)| path.ends_with("claude/settings.json"))
            .unwrap()
            .1;
        let mut eval: Value = serde_json::from_str(&in_container).unwrap();
        assert_eq!(production["sandbox"]["enabled"], true, "{station}");
        assert_eq!(
            production["sandbox"]["failIfUnavailable"], true,
            "{station}"
        );
        assert_eq!(eval["sandbox"]["enabled"], false, "{station}");
        assert_eq!(eval["sandbox"]["failIfUnavailable"], false, "{station}");
        for settings in [&mut production, &mut eval] {
            let sandbox = settings["sandbox"].as_object_mut().unwrap();
            sandbox.remove("enabled");
            sandbox.remove("failIfUnavailable");
        }
        assert_eq!(production, eval, "{station}");
    }
}

#[test]
fn render_returns_exactly_the_bytes_install_writes_for_every_role() {
    let Some(s) = setup() else { return };
    let options = s.with_mcp();
    install(&options).unwrap();
    let rendered = FsPermissionsInstaller.render(&policies(&options), &options);
    let mut seen = Vec::new();
    for file in &rendered {
        let relative = if file.name == "settings.json" {
            format!("stations/{}/claude/settings.json", file.station)
        } else {
            format!("stations/{}/{}", file.station, file.name)
        };
        assert_eq!(
            fs::read_to_string(s.file(&relative)).unwrap(),
            file.content,
            "{relative}"
        );
        seen.push(relative);
    }
    // Every generated file but the manifest is rendered: policy and settings for each station,
    // and an mcp.json for each.
    assert_eq!(seen.len(), 3 * 2);
    let mut written = Vec::new();
    files_under(&s.dir, &mut written, &s.dir);
    written.retain(|name| name != "permissions.json");
    seen.sort();
    written.sort();
    assert_eq!(seen, written);
}
