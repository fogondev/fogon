//! "Always allow" (D59, AP2): what `agents[].allow` does to the policies an install writes and to
//! the guard that reads them. An allowed rule is exactly the refused subject, for that role only,
//! and the protections that always win still win. Temporary directories only.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)] // test code may panic; the skip reason is printed on purpose

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use fogon_claude_code::{FsPermissionsInstaller, Verdict, run_guard};
use fogon_core::factory::application::{
    Drift, InstallOptions, check_role_permissions, install_role_permissions, station_config,
};
use fogon_core::factory::domain::{AllowRule, Role, StackCommands};
use fogon_yaml::EmbeddedBrigadePack;
use serde_json::{Value, json};

struct Setup {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    dir: PathBuf,
    guard: PathBuf,
}

fn setup() -> Option<Setup> {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().canonicalize().unwrap();
    if fs::metadata(&root).unwrap().uid() == 0 {
        println!("skipped: running as root, the guard would count as owned by the installer");
        return None;
    }
    let workdir = root.join("work");
    fs::create_dir_all(&workdir).unwrap();
    Some(Setup {
        dir: root.join("fogon-home"),
        guard: Path::new("/bin/ls").canonicalize().unwrap(),
        root,
        _tmp: tmp,
    })
}

impl Setup {
    fn options(&self, allow: &[(&str, AllowRule)]) -> InstallOptions {
        let mut by_role: BTreeMap<String, Vec<AllowRule>> = BTreeMap::new();
        for (role, rule) in allow {
            by_role
                .entry((*role).to_owned())
                .or_default()
                .push(rule.clone());
        }
        InstallOptions {
            project_agents: Vec::new(),
            os_sandbox: true,
            open_commands: false,
            dir: self.dir.clone(),
            guard: self.guard.clone(),
            stack_commands: StackCommands::new(vec!["node".to_owned()]),
            allow_group_writable_guard: false,
            attribution: true,
            mcp: None,
            orchestrator_host: None,
            repos: Vec::new(),
            ci_gate: None,
            workflow: None,
            allow: by_role,
        }
    }

    fn policy(&self, role: &str) -> Value {
        let text = fs::read_to_string(self.dir.join("roles").join(role).join("policy.json"));
        serde_json::from_str(&text.unwrap()).unwrap()
    }

    /// The installed guard decides `command` for `role`, as Claude Code's hook would.
    fn run(&self, role: &str, command: &str) -> Verdict {
        let event = json!({
            "tool_name": "Bash",
            "tool_input": {"command": command},
            "cwd": self.root.join("work"),
        });
        let stdin = event.to_string();
        let mut stdin = stdin.as_bytes();
        let policy = self.dir.join("roles").join(role).join("policy.json");
        run_guard(Some(&policy), &mut stdin, Some("/Users/fogon"))
    }

    fn reason(&self, role: &str, command: &str) -> Option<String> {
        match self.run(role, command) {
            Verdict::Allow => None,
            Verdict::Block { reason, .. } => Some(reason),
        }
    }
}

fn install(options: &InstallOptions) -> Result<(), String> {
    install_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, options)
        .map(|_| ())
        .map_err(|error| error.to_string())
}

fn command(program: &str) -> AllowRule {
    AllowRule::Command(program.to_owned())
}

#[test]
fn an_allowed_program_runs_for_that_role_only_and_nothing_wider() {
    let Some(s) = setup() else { return };
    install(&s.options(&[])).unwrap();
    assert_eq!(
        s.reason("developer", "pnpm add zod").as_deref(),
        Some("command not allowed for this role: pnpm")
    );
    fs::remove_dir_all(&s.dir).unwrap();

    install(&s.options(&[("developer", command("pnpm"))])).unwrap();
    assert_eq!(s.reason("developer", "pnpm add zod"), None);
    assert_eq!(s.reason("developer", "cd . && pnpm run build"), None);
    // Exactly the refused name: no sibling, no path, no other role.
    for (role, line, why) in [
        (
            "developer",
            "pnpx foo",
            "command not allowed for this role: pnpx",
        ),
        (
            "developer",
            "pnpm2 add zod",
            "command not allowed for this role: pnpm2",
        ),
        ("developer", "./pnpm add zod", "command path not allowed"),
        (
            "developer",
            "echo hi | npm view x",
            "command not allowed for this role: npm",
        ),
        (
            "ciso",
            "pnpm add zod",
            "command not allowed for this role: pnpm",
        ),
        (
            "chief-of-staff",
            "pnpm add zod",
            "command not allowed for this role: pnpm",
        ),
        (
            "qa",
            "pnpm add zod",
            "command not allowed for this role: pnpm",
        ),
    ] {
        let got = s.reason(role, line).unwrap_or_default();
        assert!(got.contains(why), "{role}: {line}: {got}");
    }
    // The policy file is the one source: the program is in `commands`, in no other list.
    let policy = s.policy("developer");
    assert!(
        policy["commands"]
            .as_array()
            .unwrap()
            .contains(&json!("pnpm"))
    );
    assert!(!policy["multica"].to_string().contains("pnpm"));
    assert!(!s.policy("ciso")["commands"].to_string().contains("pnpm"));
}

#[test]
fn what_always_wins_still_wins_for_an_allowed_program() {
    let Some(s) = setup() else { return };
    install(&s.options(&[("developer", command("pnpm"))])).unwrap();
    for line in [
        // deny_write of the role (gate configuration)
        "pnpm run build > Makefile",
        "pnpm run build > .github/workflows/ci.yml",
        // the credentials and the human's git/gh/launchers
        "pnpm install; cat ~/.ssh/id_rsa",
        "pnpm install && sudo ls",
        "pnpm install | xargs rm",
        "pnpm install; env",
        // interpreters with -c and dynamic execution
        "pnpm install; bash -c 'id'",
        "pnpm install; eval ls",
    ] {
        assert!(
            s.reason("developer", line).is_some(),
            "{line} should still be refused"
        );
    }
}

#[test]
fn write_capable_and_unknown_programs_can_never_be_allowed() {
    for program in [
        "cp",
        "mv",
        "tee",
        "touch",
        "ln",
        "install",
        "tar",
        "unzip",
        "patch",
        "ed",
        "sqlite3",
        "tmux",
        "screen",
        "nodejs",
        "pypy3",
        "madeupprogram",
    ] {
        assert!(
            command(program).check().is_err(),
            "{program} must not be allowable"
        );
    }
    for program in ["pnpm", "cat", "git", "gh"] {
        assert_eq!(command(program).check(), Ok(()), "{program}");
    }
}

#[test]
fn an_allowed_git_or_gh_keeps_the_guards_scoped_refusals() {
    let Some(s) = setup() else { return };
    install(&s.options(&[("chief-of-staff", command("git")), ("ciso", command("gh"))])).unwrap();
    for (role, line) in [
        ("chief-of-staff", "git push origin main"),
        ("chief-of-staff", "git push --force origin feature"),
        ("ciso", "gh pr merge 1"),
        ("ciso", "gh api repos/x/y"),
        ("ciso", "gh auth token"),
    ] {
        assert!(
            s.reason(role, line).is_some(),
            "{role}: {line} should still be refused"
        );
    }
}

#[test]
fn an_allowed_multica_subcommand_is_exactly_those_words() {
    let Some(s) = setup() else { return };
    // The CISO has no `issue update` today: the card for it names exactly those words.
    let before = s.options(&[]);
    install(&before).unwrap();
    let refused = s
        .reason("ciso", "multica issue update FOGO-1 --title x")
        .unwrap_or_default();
    assert!(
        refused.starts_with("multica subcommand not allowed for this role: issue update"),
        "{refused}"
    );
    fs::remove_dir_all(&s.dir).unwrap();
    let rule = AllowRule::Multica("issue update".to_owned());
    install(&s.options(&[("ciso", rule)])).unwrap();
    assert_eq!(
        s.reason("ciso", "multica issue update FOGO-1 --title x"),
        None
    );
    let other = s
        .reason("ciso", "multica issue delete FOGO-1")
        .unwrap_or_default();
    assert!(
        other.starts_with("multica subcommand not allowed for this role: issue delete"),
        "{other}"
    );
    assert!(s.reason("developer", "multica issue get FOGO-1").is_none());
}

#[test]
fn an_entry_that_can_never_be_allowed_refuses_the_whole_install_and_writes_nothing() {
    let Some(s) = setup() else { return };
    let rules = [
        ("developer", command("awk")),
        ("developer", command("bash")),
        ("developer", command("python3.12")),
        ("ciso", AllowRule::Multica("agent update".to_owned())),
        ("ciso", command("pnpm")),
    ];
    let error = install(&s.options(&rules)).unwrap_err();
    for bad in [
        "command awk",
        "command bash",
        "command python3.12",
        "multica agent update",
    ] {
        assert!(error.contains(bad), "{bad} missing from: {error}");
    }
    assert!(!error.contains("command pnpm"), "{error}");
    assert_eq!(error.lines().count(), 4, "one line per bad entry: {error}");
    assert!(!s.dir.exists(), "nothing is written");
}

#[test]
fn check_sees_no_drift_after_an_install_with_allowed_rules_and_sees_a_hand_edit() {
    let Some(s) = setup() else { return };
    let rules = [
        ("developer", command("pnpm")),
        ("developer", AllowRule::Multica("issue update".to_owned())),
    ];
    install(&s.options(&rules)).unwrap();
    let drift = check_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, &s.dir);
    assert_eq!(drift, Ok(Vec::<Drift>::new()));
    let path = s.dir.join("roles/developer/policy.json");
    let text = fs::read_to_string(&path)
        .unwrap()
        .replace("\"pnpm\"", "\"pnpm\", \"curl\"");
    fs::write(&path, text).unwrap();
    let drift =
        check_role_permissions(&EmbeddedBrigadePack, &FsPermissionsInstaller, &s.dir).unwrap();
    assert_ne!(drift.len(), 0, "a hand edit must show as drift");
}

#[test]
fn the_brigade_view_shows_an_allowed_rule_with_the_factory_as_its_source() {
    let options = setup().map(|s| s.options(&[("developer", command("pnpm"))]));
    let Some(options) = options else { return };
    let config = station_config(
        &EmbeddedBrigadePack,
        &FsPermissionsInstaller,
        &options,
        Role::Developer,
    )
    .unwrap();
    let found = config
        .rules
        .iter()
        .find(|rule| rule.rule == "command: pnpm")
        .map(|rule| rule.source.id());
    assert_eq!(found, Some("factory"));
}
