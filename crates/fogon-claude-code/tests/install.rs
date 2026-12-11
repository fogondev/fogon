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
    BrigadePack, Drift, InstallOptions, McpSettings, PermissionsInstaller, check_role_permissions,
    install_role_permissions,
};
use fogon_core::factory::domain::{Role, StackCommands};
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::Value;
use std::collections::BTreeMap;

const ROLES: [&str; 6] = [
    "chief-of-staff",
    "architect",
    "developer",
    "devops",
    "ciso",
    "qa",
];

/// The mechanical gate (D76): its settings are not the other roles' (see `ci_gate_*` tests).
const CI_GATE: &str = "ci-gate";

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
            project_agents: Vec::new(),
            os_sandbox: true,
            open_commands: false,
            dir: self.dir.clone(),
            guard: self.guard.clone(),
            stack_commands: StackCommands::new(vec!["node".to_owned(), "npm".to_owned()]),
            allow_group_writable_guard: false,
            attribution: true,
            mcp: None,
            orchestrator_host: None,
            repos: Vec::new(),
            ci_gate: None,
            workflow: None,
            allow: std::collections::BTreeMap::new(),
        }
    }

    /// The options with the memory server for the architect and the developer.
    fn with_mcp(&self) -> InstallOptions {
        InstallOptions {
            project_agents: Vec::new(),
            mcp: Some(McpSettings {
                projects: BTreeMap::new(),
                server: self.guard.clone(),
                memory: self.root.join("home/.fogon/brasa/memory.db"),
                project: "fogon".to_owned(),
                agents: BTreeMap::from([
                    ("architect".to_owned(), "arch".to_owned()),
                    ("developer".to_owned(), "dev".to_owned()),
                ]),
            }),
            ..self.options()
        }
    }

    fn check(&self) -> Vec<String> {
        check_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, &self.dir)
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
    install_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, options)
        .map(|_| ())
        .map_err(|error| error.to_string())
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
    for role in ROLES.into_iter().chain([CI_GATE]) {
        expected.push(format!("roles/{role}/claude/settings.json"));
        expected.push(format!("roles/{role}/policy.json"));
    }
    expected.sort();
    assert_eq!(found, expected);

    assert_eq!(mode(&s.dir), 0o700);
    assert_eq!(mode(&s.file("roles")), 0o700);
    assert_eq!(mode(&s.file("permissions.json")), 0o600);
    // QA's socket directory exists, private to the installing user, before any run (ADR 0016).
    assert_eq!(mode(&s.file("run")), 0o700);
    assert_eq!(mode(&s.file("run/qa-sockets")), 0o700);
    for role in ROLES {
        assert_eq!(mode(&s.file(&format!("roles/{role}"))), 0o700);
        assert_eq!(mode(&s.file(&format!("roles/{role}/claude"))), 0o700);
        assert_eq!(mode(&s.file(&format!("roles/{role}/policy.json"))), 0o600);
        let settings = s.file(&format!("roles/{role}/claude/settings.json"));
        assert_eq!(mode(&settings), 0o600);
        let value = json(&settings);
        let deny: Vec<&str> = value["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| rule.as_str().unwrap())
            .collect();
        assert!(deny.contains(&"Bash(sudo:*)"), "{role}");
        assert_eq!(
            value["hooks"]["PreToolUse"][0]["hooks"][0]["command"],
            format!(
                "{} guard --policy {}/roles/{role}/policy.json",
                s.guard.display(),
                s.dir.display()
            )
        );
    }
    let developer = json(&s.file("roles/developer/claude/settings.json"));
    let deny = developer["permissions"]["deny"].as_array().unwrap();
    for rule in [
        "Edit(*/package.json)",
        "Edit(*/Makefile)",
        "Edit(*/.github/**)",
        "Edit(*/.fogon/contracts/**)",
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
    for (id, role) in ROLES.iter().zip(Role::ALL) {
        let permissions = EmbeddedBrigadePack.role(role).unwrap().permissions;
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
        let settings = json(&s.file(&format!("roles/{id}/claude/settings.json")));
        let deny: Vec<String> = settings["permissions"]["deny"]
            .as_array()
            .unwrap()
            .iter()
            .map(|rule| rule.as_str().unwrap().to_owned())
            .collect();
        assert_eq!(deny, expected, "{id}");
        let policy = json(&s.file(&format!("roles/{id}/policy.json")));
        assert_eq!(policy["role"], *id);
        assert_eq!(policy["network"], permissions.network);
        assert_eq!(policy["deny_write"], Value::from(permissions.deny_write));
    }
}

#[test]
fn policy_commands_are_the_header_followed_by_the_stack_commands() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let developer = EmbeddedBrigadePack
        .role(Role::Developer)
        .unwrap()
        .permissions;
    let mut expected = developer.commands.clone();
    expected.extend(["node".to_owned(), "npm".to_owned()]);
    assert_eq!(
        json(&s.file("roles/developer/policy.json"))["commands"],
        Value::from(expected)
    );
}

#[test]
fn installing_twice_gives_identical_files() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let first: Vec<_> = ROLES
        .iter()
        .map(|role| fs::read(s.file(&format!("roles/{role}/claude/settings.json"))).unwrap())
        .collect();
    let manifest = fs::read(s.file("permissions.json")).unwrap();
    install(&s.options()).unwrap();
    for (role, before) in ROLES.iter().zip(first) {
        let after = fs::read(s.file(&format!("roles/{role}/claude/settings.json"))).unwrap();
        assert_eq!(before, after);
    }
    assert_eq!(manifest, fs::read(s.file("permissions.json")).unwrap());
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn install_refuses_unsuitable_paths_and_writes_nothing() {
    let Some(s) = setup() else { return };
    let with = |dir: &str, guard: &Path| InstallOptions {
        project_agents: Vec::new(),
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
                project_agents: Vec::new(),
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
                project_agents: Vec::new(),
                guard: PathBuf::from("/bin/ls;id"),
                ..s.options()
            },
            "need quoting",
        ),
        (
            "guard owned by the installing user",
            InstallOptions {
                project_agents: Vec::new(),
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
    symlink(&elsewhere, s.file("roles")).unwrap();
    let error = install(&s.options()).unwrap_err();
    assert!(
        error.contains("refusing to write through a symlink"),
        "{error}"
    );
    assert_eq!(fs::read_dir(&elsewhere).unwrap().count(), 0);
    assert!(!s.file("permissions.json").exists());

    fs::remove_file(s.file("roles")).unwrap();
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
    fs::create_dir_all(s.file("roles/developer/claude")).unwrap();
    let token = s.file("claude-oauth-token");
    fs::write(&token, "secret").unwrap();
    fs::set_permissions(&token, fs::Permissions::from_mode(0o644)).unwrap();
    let session = s.file("roles/developer/claude/session.json");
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
fn the_qa_policy_is_the_one_of_the_spec() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let policy = json(&s.file("roles/qa/policy.json"));
    assert_eq!(policy["role"], "qa");
    assert_eq!(policy["write"], serde_json::json!(["**"]));
    let denied = policy["deny_write"].as_array().unwrap();
    for control in [".github/**", "Makefile", ".cargo/**", ".fogon/scope.md"] {
        assert!(denied.contains(&Value::from(control)), "{control}");
    }
    assert_eq!(
        policy["commands"],
        serde_json::json!(["multica", "git", "gh", "fogon qa run", "node", "npm"])
    );
    assert_eq!(policy["network"], false);
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn check_reports_each_kind_of_drift() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    assert_eq!(s.check(), Vec::<String>::new());

    let policy = s.file("roles/ciso/policy.json");
    let original = fs::read(&policy).unwrap();
    fs::write(&policy, "{}").unwrap();
    assert_eq!(s.check(), [format!("differs {}", policy.display())]);
    fs::write(&policy, original).unwrap();
    fs::set_permissions(&policy, fs::Permissions::from_mode(0o600)).unwrap();

    let settings = s.file("roles/architect/claude/settings.json");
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

    let claude = s.file("roles/devops/claude");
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
        original.replace("\"format\": 1", "\"format\": 2"),
    )
    .unwrap();
    assert_eq!(s.check(), ["manifest: unknown format 2"]);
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
fn check_reports_a_changed_role_list_and_an_unsafe_guard() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let manifest = s.file("permissions.json");
    let original = fs::read_to_string(&manifest).unwrap();

    fs::write(&manifest, original.replace("\"ciso\"", "\"extra\"")).unwrap();
    let problems = s.check();
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with("roles: installed "), "{problems:?}");
    assert!(
        problems[0].ends_with("expected chief-of-staff,architect,developer,devops,ciso,qa,ci-gate")
    );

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
        project_agents: Vec::new(),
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
    for role in ROLES {
        let settings = json(&s.file(&format!("roles/{role}/claude/settings.json")));
        assert_eq!(
            settings["attribution"],
            serde_json::json!({
                "commit": "Co-authored-by: fogondev-agent <365102578+fogondev-agent@users.noreply.github.com>\nCo-Authored-By: Claude <noreply@anthropic.com>",
                "pr": "Built with [Fogón](https://fogon.dev) · 🤖 Generated with [Claude Code](https://claude.com/claude-code)",
            }),
            "{role}"
        );
    }
    assert_eq!(json(&s.file("permissions.json"))["attribution"], true);
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn attribution_off_leaves_no_fogon_attribution_and_check_honors_it() {
    let Some(s) = setup() else { return };
    let options = InstallOptions {
        project_agents: Vec::new(),
        attribution: false,
        ..s.options()
    };
    install(&options).unwrap();
    for role in ROLES {
        let text =
            fs::read_to_string(s.file(&format!("roles/{role}/claude/settings.json"))).unwrap();
        assert!(!text.contains("attribution"), "{role}");
        assert!(!text.contains("fogondev-agent"), "{role}");
        assert!(!text.contains("fogon.dev"), "{role}");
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
fn install_writes_an_mcp_json_for_each_role_with_an_agent() {
    let Some(s) = setup() else { return };
    let options = s.with_mcp();
    install(&options).unwrap();

    let path = s.file("roles/architect/mcp.json");
    assert_eq!(mode(&path), 0o600);
    let value = json(&path);
    let server = &value["mcpServers"]["fogon-memory"];
    assert_eq!(server["command"], s.guard.to_str().unwrap());
    let db = s.root.join("home/.fogon/brasa/memory.db");
    // No role of the embedded pack reads outside text, so no `--outside-role` (D67, E1).
    assert_eq!(
        server["args"],
        serde_json::json!([
            "serve",
            "--project",
            "fogon",
            "--role",
            "architect",
            "--agent",
            "arch",
            "--db",
            db.to_str().unwrap(),
            "--budget",
            "12000"
        ])
    );
    assert_eq!(
        json(&s.file("roles/developer/mcp.json"))["mcpServers"]["fogon-memory"]["args"][6],
        "dev"
    );
    // A role without an agent gets no file.
    assert!(!s.file("roles/ciso/mcp.json").exists());
    assert_eq!(s.check(), Vec::<String>::new());
}

#[test]
fn check_reports_a_missing_or_changed_mcp_json() {
    let Some(s) = setup() else { return };
    install(&s.with_mcp()).unwrap();
    let path = s.file("roles/developer/mcp.json");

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

/// FOGO-79: `policy.json` carries the role's `multica` list, and `settings.json` pins git.
#[test]
fn policy_has_the_multica_list_and_settings_pin_the_git_configuration() {
    let Some(setup) = setup() else { return };
    install(&setup.options()).unwrap();
    for role in ROLES {
        let policy = json(&setup.file(&format!("roles/{role}/policy.json")));
        let listed = EmbeddedBrigadePack
            .role(Role::parse(role).unwrap())
            .unwrap()
            .permissions
            .multica;
        assert_eq!(
            policy["multica"],
            serde_json::json!(listed.names()),
            "{role}"
        );
        let text = fs::read_to_string(setup.file(&format!("roles/{role}/policy.json"))).unwrap();
        assert!(text.find("\"commands\"") < text.find("\"multica\""));
        // Only QA has the `gh` list; the other roles' policies are as before. QA automation (D77)
        // commits and pushes its test branch, so it has no `git_scope: workdir` any more.
        if role == "qa" {
            assert!(policy.get("git_scope").is_none());
            assert_eq!(
                policy["gh"],
                serde_json::json!([
                    "pr create",
                    "pr edit",
                    "pr view",
                    "pr diff",
                    "pr checks",
                    "pr list",
                    "run view",
                    "run list"
                ])
            );
        } else {
            assert!(
                policy.get("git_scope").is_none() && policy.get("gh").is_none(),
                "{role}"
            );
        }
        let settings = json(&setup.file(&format!("roles/{role}/claude/settings.json")));
        assert_eq!(
            settings["env"],
            serde_json::json!({
                "GIT_CONFIG_COUNT": "4",
                "GIT_CONFIG_KEY_0": "safe.bareRepository", "GIT_CONFIG_VALUE_0": "explicit",
                "GIT_CONFIG_KEY_1": "core.fsmonitor", "GIT_CONFIG_VALUE_1": "false",
                "GIT_CONFIG_KEY_2": "protocol.ext.allow", "GIT_CONFIG_VALUE_2": "never",
                "GIT_CONFIG_KEY_3": "core.pager", "GIT_CONFIG_VALUE_3": "cat",
            }),
            "{role}"
        );
    }
}

/// D68 (CISO G1 and H3 on FOGO-116): every role's Bash, `multica` included, runs in Claude
/// Code's OS sandbox, so the code a role runs (`make test`, a pull request's build) cannot reach
/// Brasa's database or Multica's task file, and cannot step out of the sandbox.
#[test]
fn every_role_runs_bash_in_the_os_sandbox() {
    let Some(setup) = setup() else { return };
    let options = InstallOptions {
        project_agents: Vec::new(),
        orchestrator_host: Some("multica.example".to_owned()),
        ..setup.options()
    };
    install(&options).unwrap();
    for role in ROLES {
        let settings = json(&setup.file(&format!("roles/{role}/claude/settings.json")));
        let sandbox = &settings["sandbox"];
        assert_eq!(sandbox["enabled"], true, "{role}");
        assert_eq!(sandbox["failIfUnavailable"], true, "{role}");
        assert_eq!(sandbox["allowUnsandboxedCommands"], false, "{role}");
        assert!(sandbox.get("excludedCommands").is_none(), "{role}");
        let deny_read = sandbox["filesystem"]["denyRead"].as_array().unwrap();
        for path in [
            "~/.fogon/brasa",
            "~/.fogon/fogond",
            "~/.fogon/fogond.json",
            "~/.multica",
            "~/.ssh",
        ] {
            assert!(deny_read.contains(&Value::from(path)), "{role}: {path}");
        }
        let write = sandbox["filesystem"]["allowWrite"].as_array().unwrap();
        // Only QA may write under `~/.fogon`, and only in its socket directory (ADR 0016).
        let under_fogon: Vec<&str> = write
            .iter()
            .map(|p| p.as_str().unwrap())
            .filter(|p| p.starts_with("~/.fogon"))
            .collect();
        let qa_dir = if role == "qa" {
            vec!["~/.fogon/run/qa-sockets"]
        } else {
            vec![]
        };
        assert_eq!(under_fogon, qa_dir, "{role}");
        let network = &sandbox["network"];
        assert_eq!(network["strictAllowlist"], true, "{role}");
        let domains = network["allowedDomains"].as_array().unwrap();
        assert!(domains.contains(&Value::from("github.com")), "{role}");
        // CI logs, so a role can read why a check failed.
        assert!(
            domains.contains(&Value::from(
                "results-receiver.actions.githubusercontent.com"
            )),
            "{role}"
        );
        assert!(domains.contains(&Value::from("multica.example")), "{role}");
        let lookups = network["allowMachLookup"].as_array().unwrap();
        assert!(lookups.contains(&Value::from("com.apple.trustd.agent")));
        // CISO H2: the Docker engine only for the roles that run docker.
        // FOGO-140: QA's emulators listen in one directory of its own, for no other role.
        let sockets = match role {
            "developer" | "devops" => {
                serde_json::json!(["~/.fogon/run/sccache.sock", "~/.colima/default/docker.sock"])
            }
            "qa" => serde_json::json!(["~/.fogon/run/sccache.sock", "~/.fogon/run/qa-sockets"]),
            _ => serde_json::json!(["~/.fogon/run/sccache.sock"]),
        };
        assert_eq!(network["allowUnixSockets"], sockets, "{role}");
    }
    assert_eq!(setup.check(), Vec::<String>::new());
}

#[test]
fn without_an_orchestrator_host_only_the_fixed_domains_are_allowed() {
    let Some(setup) = setup() else { return };
    install(&setup.options()).unwrap();
    let settings = json(&setup.file("roles/developer/claude/settings.json"));
    let domains = settings["sandbox"]["network"]["allowedDomains"]
        .as_array()
        .unwrap();
    assert!(!domains.iter().any(|d| d == "multica.example"));
    assert!(domains.contains(&Value::from("index.crates.io")));
}

/// CISO E1 on FOGO-116: the roles that read outside text come from the installed policies, not
/// from a list written by hand.
#[test]
fn the_outside_roles_come_from_the_policies_with_network() {
    let Some(s) = setup() else { return };
    let stack = StackCommands::new(Vec::new());
    let mut policies: Vec<_> = Role::ALL
        .into_iter()
        .map(|role| {
            let doc = EmbeddedBrigadePack.role(role).unwrap();
            fogon_core::factory::application::role_policy(role, &doc.permissions, &stack)
        })
        .collect();
    for policy in &mut policies {
        policy.network = matches!(policy.role.as_str(), "qa" | "devops");
    }
    FsPermissionsInstaller
        .install(&policies, &s.with_mcp())
        .unwrap();
    let args = &json(&s.file("roles/architect/mcp.json"))["mcpServers"]["fogon-memory"]["args"];
    let args: Vec<&str> = args
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    assert_eq!(
        args[11..],
        ["--outside-role", "devops", "--outside-role", "qa"]
    );
}

/// D70: before every turn, outside the sandbox, `fogon prepare-run` clones the project
/// repositories the run directory lacks; without repositories there is no such hook.
#[test]
fn every_role_clones_the_project_repositories_before_each_turn() {
    let Some(setup) = setup() else { return };
    let repos = vec![
        "https://github.com/fogondev/fogon".to_owned(),
        "https://github.com/fogondev/fogon.dev".to_owned(),
    ];
    let options = InstallOptions {
        project_agents: Vec::new(),
        repos: repos.clone(),
        ..setup.options()
    };
    install(&options).unwrap();
    let guard = setup.guard.display();
    for role in ROLES {
        let settings = json(&setup.file(&format!("roles/{role}/claude/settings.json")));
        let hook = &settings["hooks"]["UserPromptSubmit"][0]["hooks"][0];
        assert_eq!(hook["type"], "command", "{role}");
        assert_eq!(
            hook["command"],
            format!(
                "{guard} prepare-run --repo 'https://github.com/fogondev/fogon' \
                 --repo 'https://github.com/fogondev/fogon.dev'"
            ),
            "{role}"
        );
        assert_eq!(hook["timeout"], 300, "{role}");
    }
    assert!(setup.check().is_empty(), "{:?}", setup.check());

    install(&setup.options()).unwrap();
    let settings = json(&setup.file("roles/qa/claude/settings.json"));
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
        let options = InstallOptions {
            project_agents: Vec::new(),
            repos: vec![url.to_owned()],
            ..setup.options()
        };
        let refused = install(&options).unwrap_err();
        assert!(refused.contains("repository"), "{url}: {refused}");
        assert!(!setup.dir.join("permissions.json").exists(), "{url}");
    }
}

/// D64, Brasa step 3: before every turn, outside the sandbox, `fogon-mcp pack` puts the run's
/// context pack in the context of each role with an agent, within the role's budget (ADR-001:
/// from 4 k for the Chief of Staff and DevOps to 12 k for the Architect).
#[test]
fn every_role_with_an_agent_gets_its_context_pack_before_each_turn() {
    let Some(s) = setup() else { return };
    let options = InstallOptions {
        project_agents: Vec::new(),
        repos: vec!["https://github.com/fogondev/fogon".to_owned()],
        ..s.with_mcp()
    };
    install(&options).unwrap();
    let server = s.guard.display();
    let db = s.root.join("home/.fogon/brasa/memory.db");
    let db = db.display();
    for (role, agent, budget) in [("architect", "arch", 12_000), ("developer", "dev", 8_000)] {
        let settings = json(&s.file(&format!("roles/{role}/claude/settings.json")));
        let hooks = &settings["hooks"]["UserPromptSubmit"][0]["hooks"];
        assert!(
            hooks[0]["command"]
                .as_str()
                .unwrap()
                .contains(" prepare-run "),
            "{role}"
        );
        assert_eq!(
            hooks[1]["command"],
            format!(
                "{server} pack --project fogon --role {role} --agent {agent} --db {db} --budget {budget}"
            ),
            "{role}"
        );
        assert_eq!(hooks[1]["timeout"], 60, "{role}");
        // D71: when a turn would end, the reflection check, with the same flags.
        let stop = &settings["hooks"]["Stop"][0]["hooks"][0];
        assert_eq!(
            stop["command"],
            format!(
                "{server} reflected --project fogon --role {role} --agent {agent} --db {db} --budget {budget}"
            ),
            "{role}"
        );
        assert_eq!(stop["timeout"], 60, "{role}");
        // The server the role calls ranks with the same budget.
        let args =
            json(&s.file(&format!("roles/{role}/mcp.json")))["mcpServers"]["fogon-memory"]["args"]
                .clone();
        assert_eq!(args[10], budget.to_string(), "{role}");
    }
    // A role with no agent has no memory to push, and no reflection to check.
    let ciso = json(&s.file("roles/ciso/claude/settings.json"));
    assert!(ciso["hooks"].get("Stop").is_none());
    assert_eq!(
        ciso["hooks"]["UserPromptSubmit"][0]["hooks"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(s.check().is_empty(), "{:?}", s.check());

    // Without repositories the pack still arrives.
    install(&s.with_mcp()).unwrap();
    let hooks = &json(&s.file("roles/developer/claude/settings.json"))["hooks"]["UserPromptSubmit"]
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
    let policies = Role::ALL
        .iter()
        .map(|role| {
            let doc = EmbeddedBrigadePack.role(*role).unwrap();
            fogon_core::factory::application::role_policy(*role, &doc.permissions, &stack)
        })
        .collect();
    let renderer =
        fogon_claude_code::ClaudeInstallRenderer::new(policies, "/opt/fogon/bin/fogon", true);
    for role in ROLES {
        let production = fs::read_to_string(s.file(&format!("roles/{role}/claude/settings.json")))
            .unwrap()
            .replace(s.dir.to_str().unwrap(), "/eval/config")
            .replace(s.guard.to_str().unwrap(), "/opt/fogon/bin/fogon");
        let mut production: Value = serde_json::from_str(&production).unwrap();
        let in_container =
            fogon_core::evals::application::InstallRenderer::expected(&renderer, role)
                .unwrap()
                .into_iter()
                .find(|(path, _)| path.ends_with("claude/settings.json"))
                .unwrap()
                .1;
        let mut eval: Value = serde_json::from_str(&in_container).unwrap();
        assert_eq!(production["sandbox"]["enabled"], true, "{role}");
        assert_eq!(production["sandbox"]["failIfUnavailable"], true, "{role}");
        assert_eq!(eval["sandbox"]["enabled"], false, "{role}");
        assert_eq!(eval["sandbox"]["failIfUnavailable"], false, "{role}");
        for settings in [&mut production, &mut eval] {
            let sandbox = settings["sandbox"].as_object_mut().unwrap();
            sandbox.remove("enabled");
            sandbox.remove("failIfUnavailable");
        }
        assert_eq!(production, eval, "{role}");
    }
}

#[test]
fn render_returns_exactly_the_bytes_install_writes_for_every_role() {
    let Some(s) = setup() else { return };
    let options = s.with_mcp();
    install(&options).unwrap();
    let policies: Vec<_> = Role::ALL
        .into_iter()
        .map(|role| {
            fogon_core::factory::application::role_policy(
                role,
                &EmbeddedBrigadePack.role(role).unwrap().permissions,
                &options.stack_commands,
            )
        })
        .collect();
    let rendered = FsPermissionsInstaller.render(&policies, &options);
    let mut seen = Vec::new();
    for file in &rendered {
        let relative = if file.name == "settings.json" {
            format!("roles/{}/claude/settings.json", file.role)
        } else {
            format!("roles/{}/{}", file.role, file.name)
        };
        assert_eq!(
            fs::read_to_string(s.file(&relative)).unwrap(),
            file.content,
            "{relative}"
        );
        seen.push(relative);
    }
    // Every generated file but the manifest is rendered: policy and settings for each role,
    // and an mcp.json for the two roles with an agent.
    assert_eq!(seen.len(), 7 * 2 + 2);
    let mut written = Vec::new();
    files_under(&s.dir, &mut written, &s.dir);
    written.retain(|name| name != "permissions.json");
    seen.sort();
    written.sort();
    assert_eq!(seen, written);
}

fn gate_options(s: &Setup) -> InstallOptions {
    use fogon_core::factory::application::{CiGateProject, CiGateSettings};
    InstallOptions {
        project_agents: Vec::new(),
        ci_gate: Some(CiGateSettings {
            gh: s.guard.clone(),
            chief_of_staff: "11111111-2222-3333-4444-555555555555".to_owned(),
            projects: vec![
                CiGateProject {
                    id: "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee".to_owned(),
                    url: "https://github.com/fogondev/fogon".to_owned(),
                    base: "develop".to_owned(),
                },
                CiGateProject {
                    id: "99999999-bbbb-cccc-dddd-eeeeeeeeeeee".to_owned(),
                    url: "https://github.com/fogondev/other".to_owned(),
                    base: "release/1.x".to_owned(),
                },
            ],
        }),
        ..s.with_mcp()
    }
}

/// AC30: one `UserPromptSubmit` hook with the absolute `gh`, the Chief of Staff's id, one
/// `--project` per `ci` project and timeout 2100; no other hook but the guard; every tool denied.
#[test]
fn ci_gate_settings_have_the_one_hook_and_deny_every_tool() {
    let Some(s) = setup() else { return };
    install(&gate_options(&s)).unwrap();
    let settings = json(&s.file("roles/ci-gate/claude/settings.json"));
    let hooks = &settings["hooks"];
    let submit = hooks["UserPromptSubmit"].as_array().unwrap();
    assert_eq!(submit.len(), 1);
    assert_eq!(submit[0]["hooks"].as_array().unwrap().len(), 1);
    assert_eq!(submit[0]["hooks"][0]["timeout"], 2100);
    assert_eq!(
        submit[0]["hooks"][0]["command"],
        format!(
            "{guard} gate integration --gh {guard} --chief-of-staff 11111111-2222-3333-4444-555555555555 \
             --project aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee=https://github.com/fogondev/fogon@develop \
             --project 99999999-bbbb-cccc-dddd-eeeeeeeeeeee=https://github.com/fogondev/other@release/1.x",
            guard = s.guard.display()
        )
    );
    assert!(hooks.get("Stop").is_none());
    assert_eq!(hooks["PreToolUse"].as_array().unwrap().len(), 1);
    let deny: Vec<&str> = settings["permissions"]["deny"]
        .as_array()
        .unwrap()
        .iter()
        .map(|rule| rule.as_str().unwrap())
        .collect();
    for tool in [
        "Bash",
        "Read",
        "Edit",
        "Write",
        "MultiEdit",
        "NotebookEdit",
        "Glob",
        "Grep",
        "WebFetch",
        "WebSearch",
        "Task",
        "TodoWrite",
        "Skill",
        "Agent",
        "mcp__*",
    ] {
        assert!(deny.contains(&tool), "{tool}");
    }
    assert!(settings.get("mcpServers").is_none());
    // The other roles keep their own hooks: no gate hook leaks to them.
    let developer = json(&s.file("roles/developer/claude/settings.json"));
    let text = developer["hooks"].to_string();
    assert!(!text.contains("gate integration"), "{text}");
}

/// N3: the role has no MCP server, even when the factory has an agent with its role.
#[test]
fn ci_gate_gets_no_mcp_json_and_no_memory_hooks() {
    use fogon_core::factory::application::McpSettings;
    let Some(s) = setup() else { return };
    let mut options = gate_options(&s);
    options.mcp = Some(McpSettings {
        projects: BTreeMap::new(),
        agents: BTreeMap::from([("ci-gate".to_owned(), "gate".to_owned())]),
        ..options.mcp.unwrap()
    });
    install(&options).unwrap();
    assert!(!s.file("roles/ci-gate/mcp.json").exists());
    let settings = fs::read_to_string(s.file("roles/ci-gate/claude/settings.json")).unwrap();
    assert!(!settings.contains("fogon-mcp") && !settings.contains(" pack "));
    assert!(!settings.contains("prepare-run"));
}

/// Without the gate's inputs the role still has no tool and no hook that could run anything.
#[test]
fn ci_gate_without_inputs_has_no_user_prompt_hook() {
    let Some(s) = setup() else { return };
    install(&s.options()).unwrap();
    let settings = json(&s.file("roles/ci-gate/claude/settings.json"));
    assert!(settings["hooks"].get("UserPromptSubmit").is_none());
    assert!(settings["permissions"]["deny"].as_array().unwrap().len() >= 15);
}

#[test]
fn ci_gate_inputs_are_recorded_for_check_and_refused_when_unsafe() {
    let Some(s) = setup() else { return };
    install(&gate_options(&s)).unwrap();
    assert_eq!(s.check(), Vec::<String>::new());

    for (what, bad) in [
        ("base with a space", ("develop x", "https://github.com/a/b")),
        (
            "base starting with a dash",
            ("-x", "https://github.com/a/b"),
        ),
        ("quote in the URL", ("develop", "https://github.com/a/b'x")),
    ] {
        let mut options = gate_options(&s);
        options.ci_gate.as_mut().unwrap().projects[0].base = bad.0.to_owned();
        options.ci_gate.as_mut().unwrap().projects[0].url = bad.1.to_owned();
        assert!(install(&options).is_err(), "{what}");
    }
    let mut options = gate_options(&s);
    options.ci_gate.as_mut().unwrap().gh = PathBuf::from("gh");
    assert!(install(&options).unwrap_err().contains("absolute"));
}
