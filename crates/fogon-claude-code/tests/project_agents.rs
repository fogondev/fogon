//! The install of project agents (D105): one station per project, with its own settings, policy,
//! memory binding and clone hook. Temporary directories only; never a real home directory.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::print_stdout)] // test code may panic

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use fogon_claude_code::{FsPermissionsInstaller, FsSkillInstaller};
use fogon_core::factory::application::{
    Drift, InstallOptions, McpSettings, PermissionsInstaller, ProjectAgent, check_permissions,
    install_permissions, install_skills,
};
use fogon_core::factory::domain::{AllowRule, Limits, StackCommands};
use fogon_yaml::EmbeddedSkillPack;
use serde_json::Value;

struct Setup {
    _tmp: tempfile::TempDir,
    dir: PathBuf,
    guard: PathBuf,
    memory: PathBuf,
}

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
        memory: root.join("home/.fogon/brasa/memory.db"),
        _tmp: tmp,
    })
}

impl Setup {
    fn options(&self) -> InstallOptions {
        let agent = |name: &str| ProjectAgent {
            station: name.to_owned(),
            repos: vec![format!("https://github.com/acme/{name}")],
            limits: None,
        };
        InstallOptions {
            project_agents: vec![agent("shop"), agent("blog")],
            os_sandbox: true,
            open_commands: false,
            dir: self.dir.clone(),
            guard: self.guard.clone(),
            stack_commands: StackCommands::new(vec!["cargo".to_owned()]),
            allow_group_writable_guard: false,
            attribution: true,
            mcp: Some(McpSettings {
                projects: BTreeMap::from([
                    ("shop".to_owned(), "shop".to_owned()),
                    ("blog".to_owned(), "blog".to_owned()),
                ]),
                server: self.guard.clone(),
                memory: self.memory.clone(),
                state: self.dir.join("state.db"),
            }),
            orchestrator_host: None,
            allow: BTreeMap::new(),
        }
    }

    fn json(&self, relative: &str) -> Value {
        serde_json::from_str(&fs::read_to_string(self.dir.join(relative)).unwrap()).unwrap()
    }
}

fn install(options: &InstallOptions) {
    install_permissions(&FsPermissionsInstaller, options).unwrap();
}

#[test]
fn each_project_gets_its_own_config_dir_with_policy_guard_hook_and_no_other_stations() {
    let Some(s) = setup() else { return };
    install(&s.options());
    let mut stations: Vec<String> = fs::read_dir(s.dir.join("stations"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    stations.sort_unstable();
    assert_eq!(stations, ["blog", "shop"], "one station per project agent");
    for station in ["shop", "blog"] {
        let settings = s.json(&format!("stations/{station}/claude/settings.json"));
        let guard = settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert!(
            guard.ends_with(&format!(
                "guard --policy {}/stations/{station}/policy.json",
                s.dir.display()
            )),
            "{guard}"
        );
        assert_eq!(settings["sandbox"]["enabled"], true);
    }
}

#[test]
fn the_agent_with_limits_gets_the_meter_hook_with_them_and_the_manifest_keeps_them() {
    let Some(s) = setup() else { return };
    let mut options = s.options();
    options.project_agents[0].limits = Some(Limits {
        tokens: Some(400_000),
        minutes: Some(60),
    });
    install(&options);
    // The meter among the agent's `PostToolUse` hooks (the skill hook may sit beside it).
    let hook = |station: &str| {
        s.json(&format!("stations/{station}/claude/settings.json"))["hooks"]["PostToolUse"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|matcher| matcher["hooks"][0]["command"].clone())
            .find(|command| command.as_str().is_some_and(|c| c.contains("turn-meter")))
            .unwrap_or(Value::Null)
    };
    let command = hook("shop");
    assert!(
        command
            .as_str()
            .unwrap()
            .ends_with(" turn-meter --tokens 400000 --minutes 60"),
        "{command}"
    );
    assert_eq!(hook("blog"), Value::Null, "no limits, no meter");
    let recorded = FsPermissionsInstaller.recorded_options(&s.dir).unwrap();
    assert_eq!(
        recorded.project_agents[0].limits,
        options.project_agents[0].limits
    );
    assert_eq!(recorded.project_agents[1].limits, None);
    assert_eq!(
        check_permissions(&FsPermissionsInstaller, &s.dir).unwrap(),
        []
    );
}

#[test]
fn the_agents_memory_server_is_told_where_the_problem_reports_go() {
    let Some(s) = setup() else { return };
    install(&s.options());
    let mcp = s.json("stations/shop/mcp.json");
    let args: Vec<&str> = mcp["mcpServers"]["fogon-memory"]["args"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a.as_str().unwrap())
        .collect();
    let at = args
        .iter()
        .position(|a| *a == "--state-db")
        .expect("the flag");
    assert_eq!(args[at + 1], s.dir.join("state.db").display().to_string());
    // The recorded options keep it, so `fogon permissions check` regenerates the same files.
    let recorded = FsPermissionsInstaller.recorded_options(&s.dir).unwrap();
    assert_eq!(recorded.mcp.unwrap().state, s.dir.join("state.db"));
    assert_eq!(
        check_permissions(&FsPermissionsInstaller, &s.dir).unwrap(),
        []
    );
}

#[test]
fn the_policy_writes_the_repo_but_denies_the_gate_files_and_has_the_stack_commands() {
    let Some(s) = setup() else { return };
    install(&s.options());
    let policy = s.json("stations/shop/policy.json");
    assert_eq!(policy["write"], serde_json::json!(["**"]));
    let denied: Vec<&str> = policy["deny_write"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for gate in [
        ".github/**",
        "Makefile",
        "deny.toml",
        ".cargo/**",
        "scripts/**",
        "package.json",
    ] {
        assert!(
            denied.contains(&gate),
            "{gate} must stay denied: {denied:?}"
        );
    }
    let commands: Vec<&str> = policy["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap())
        .collect();
    for program in ["git", "gh", "docker", "make", "fogon qa run", "cargo"] {
        assert!(commands.contains(&program), "{program}: {commands:?}");
    }
    // Claude Code's own deny rules carry the same files, so the model is stopped before the hook.
    let settings = s.json("stations/shop/claude/settings.json");
    let deny = settings["permissions"]["deny"].to_string();
    assert!(deny.contains(".github/**"), "{deny}");
}

#[test]
fn memory_and_the_clone_hook_are_bound_to_the_stations_own_project() {
    let Some(s) = setup() else { return };
    install(&s.options());
    for station in ["shop", "blog"] {
        let mcp = s.json(&format!("stations/{station}/mcp.json"));
        let args: Vec<String> = mcp["mcpServers"]["fogon-memory"]["args"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect();
        let at = args.iter().position(|a| a == "--project").unwrap();
        assert_eq!(args[at + 1], station, "{args:?}");
        assert_eq!(args.iter().filter(|a| *a == "--project").count(), 1);

        let settings = s.json(&format!("stations/{station}/claude/settings.json"));
        let hooks = settings["hooks"]["UserPromptSubmit"].to_string();
        assert!(hooks.contains(&format!("--project {station} ")), "{hooks}");
        // Only the station's own repository is cloned.
        assert!(
            hooks.contains(&format!("https://github.com/acme/{station}")),
            "{hooks}"
        );
        let other = if station == "shop" { "blog" } else { "shop" };
        assert!(
            !hooks.contains(&format!("https://github.com/acme/{other}")),
            "{hooks}"
        );
        assert!(!hooks.contains(&format!("--project {other}")), "{hooks}");
    }
}

#[test]
fn the_skills_are_installed_into_each_project_agents_config_dir() {
    let Some(s) = setup() else { return };
    install(&s.options());
    let dirs: Vec<PathBuf> = ["shop", "blog"]
        .iter()
        .map(|station| s.dir.join("stations").join(station).join("claude"))
        .collect();
    install_skills(&EmbeddedSkillPack, &FsSkillInstaller, &dirs).unwrap();
    for dir in &dirs {
        let skills: Vec<_> = fs::read_dir(dir.join("skills")).unwrap().collect();
        assert!(!skills.is_empty(), "{}", dir.display());
    }
}

#[test]
fn check_reads_the_recorded_project_agents_and_finds_no_drift_until_a_file_changes() {
    let Some(s) = setup() else { return };
    install(&s.options());
    let drift = |s: &Setup| -> Vec<String> {
        check_permissions(&FsPermissionsInstaller, &s.dir)
            .unwrap()
            .into_iter()
            .map(|Drift(line)| line)
            .collect()
    };
    assert_eq!(drift(&s), Vec::<String>::new());
    let path = s.dir.join("stations/shop/policy.json");
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("\"network\": false", "\"network\": true");
    fs::write(&path, edited).unwrap();
    let found = drift(&s);
    assert!(found.iter().any(|line| line.contains("shop")), "{found:?}");
}

#[test]
fn the_project_agent_gets_the_qa_sockets_and_the_install_makes_their_directory() {
    let Some(setup) = setup() else { return };
    install(&setup.options());
    for station in ["shop", "blog"] {
        let settings = setup.json(&format!("stations/{station}/claude/settings.json"));
        let sandbox = &settings["sandbox"];
        let sockets = "~/.fogon/run/qa-sockets";
        let has = |value: &Value| {
            value
                .as_array()
                .unwrap()
                .iter()
                .any(|entry| entry == sockets)
        };
        assert!(has(&sandbox["network"]["allowUnixSockets"]), "{station}");
        assert!(has(&sandbox["filesystem"]["allowWrite"]), "{station}");
    }
    assert!(setup.dir.join("run/qa-sockets").is_dir());
}

#[test]
fn the_install_builds_one_policy_per_project_agent_named_after_it() {
    let Some(s) = setup() else { return };
    install(&s.options());
    for station in ["shop", "blog"] {
        let policy = s.json(&format!("stations/{station}/policy.json"));
        assert_eq!(policy["station"], station);
        assert!(policy.get("role").is_none(), "{policy}");
    }
}

#[test]
fn a_permitir_siempre_rule_reaches_only_the_policy_of_its_station() {
    let Some(s) = setup() else { return };
    let mut options = s.options();
    options.allow = BTreeMap::from([(
        "shop".to_owned(),
        vec![
            AllowRule::Command("pnpm".to_owned()),
            AllowRule::Multica("issue create".to_owned()),
        ],
    )]);
    install_permissions(&FsPermissionsInstaller, &options).unwrap();
    let list = |station: &str, key: &str| -> Vec<String> {
        s.json(&format!("stations/{station}/policy.json"))[key]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    };
    assert!(list("shop", "commands").contains(&"pnpm".to_owned()));
    assert!(list("shop", "multica").contains(&"issue create".to_owned()));
    assert!(!list("blog", "commands").contains(&"pnpm".to_owned()));
    assert!(!list("blog", "multica").contains(&"issue create".to_owned()));
    // The recorded inputs keep the rule, so `check` finds no drift and sees the same policy.
    let drift = check_permissions(&FsPermissionsInstaller, &s.dir).unwrap();
    assert!(drift.is_empty(), "{drift:?}");
}

#[test]
fn the_memory_server_is_told_whether_the_agents_policy_has_network() {
    use fogon_core::factory::application::agent_policy;
    // The agent policy has no network today, so the flag is absent from every station's args.
    let Some(s) = setup() else { return };
    install(&s.options());
    assert!(!agent_policy("shop", &StackCommands::new(Vec::new())).network);
    let mcp = s.json("stations/shop/mcp.json").to_string();
    assert!(!mcp.contains("--network"), "{mcp}");
}

#[test]
fn every_project_agent_notes_the_skills_it_loads_in_the_state_database() {
    let Some(s) = setup() else { return };
    install(&s.options());
    for station in ["shop", "blog"] {
        let settings = s.json(&format!("stations/{station}/claude/settings.json"));
        let skill = settings["hooks"]["PostToolUse"]
            .as_array()
            .unwrap()
            .iter()
            .find(|matcher| matcher["matcher"] == "Skill|Read")
            .unwrap_or_else(|| panic!("no skill hook for {station}"));
        let command = skill["hooks"][0]["command"].as_str().unwrap();
        assert!(
            command.contains(" skill-loaded --project ")
                && command.ends_with(&s.dir.join("state.db").display().to_string()),
            "{command}"
        );
    }
}
