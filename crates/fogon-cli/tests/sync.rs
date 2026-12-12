//! `fogon sync`: applies `factory.yaml` to the orchestrator, the local store or a remote one,
//! with the plan, its fingerprint and the confirmation of D95. Nothing is ever deleted.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

mod support;

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use fogon_orchestrator_client::UserClient;
use support::{Machine, Server, text};

fn factory(mode: &str, projects: &[(&str, &str)]) -> String {
    let mut yaml = format!(
        "orchestrator:\n  {mode}\nproviders: [claude-code]\nmemory:\n  repo: https://github.com/acme/memory\nagent_profiles:\n  - name: default\n    provider: claude-code\nprojects:\n"
    );
    if projects.is_empty() {
        yaml.push_str("  []\n");
    }
    for (name, prefix) in projects {
        let _ = write!(
            yaml,
            "  - name: {name}\n    key_prefix: {prefix}\n    agent_profile: default\n    repos:\n      - url: https://github.com/acme/{name}\n        home: true\n"
        );
    }
    yaml
}

fn local(projects: &[(&str, &str)]) -> String {
    factory("mode: local\n  runtime:\n    launcher: host", projects)
}

fn write_factory(machine: &Machine, yaml: &str) -> PathBuf {
    let dir = machine.home.path().join(".fogon");
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join("factory.yaml");
    fs::write(&path, yaml).unwrap();
    path
}

fn state(machine: &Machine) -> String {
    machine.home.path().join("state.db").display().to_string()
}

fn sync(machine: &Machine, extra: &[&str]) -> std::process::Output {
    let state = state(machine);
    let mut args = vec!["sync", "--state", state.as_str()];
    args.extend_from_slice(extra);
    machine.run(&args, "")
}

/// The fingerprint a plan printed.
fn fingerprint(plan: &str) -> String {
    plan.lines()
        .find_map(|line| line.strip_prefix("Plan fingerprint: "))
        .unwrap_or_else(|| panic!("no fingerprint in {plan}"))
        .trim()
        .to_owned()
}

#[test]
fn the_plan_of_a_local_orchestrator_changes_nothing_and_names_a_fingerprint() {
    let machine = Machine::new();
    write_factory(&machine, &local(&[("web", "WEB")]));
    let first = sync(&machine, &[]);
    assert_eq!(first.status.code(), Some(0), "{}", text(&first.stderr));
    let shown = text(&first.stdout);
    assert!(shown.contains("applying to this machine"), "{shown}");
    assert!(shown.contains("+ create web"), "{shown}");
    let again = sync(&machine, &[]);
    // Nothing was applied: the same plan, the same fingerprint.
    assert_eq!(
        fingerprint(&shown),
        fingerprint(&text(&again.stdout)),
        "{shown}"
    );
}

#[test]
fn apply_with_the_fingerprint_creates_the_project_and_the_next_plan_is_empty() {
    let machine = Machine::new();
    write_factory(&machine, &local(&[("web", "WEB")]));
    let plan = text(&sync(&machine, &[]).stdout);
    let applied = sync(&machine, &["--apply", &fingerprint(&plan)]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let shown = text(&applied.stdout);
    assert!(shown.contains("create project web"), "{shown}");
    // The agent of the legacy profile and the project: two changes (D139).
    assert!(shown.contains("create agent default"), "{shown}");
    assert!(shown.contains("Applied 2 changes."), "{shown}");
    let next = text(&sync(&machine, &[]).stdout);
    assert!(next.contains("No changes."), "{next}");
}

#[test]
fn a_wrong_fingerprint_is_refused_and_nothing_is_applied() {
    let machine = Machine::new();
    write_factory(&machine, &local(&[("web", "WEB")]));
    let refused = sync(&machine, &["--apply", "0000000000000000"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        text(&refused.stderr).contains("the plan changed since it was reviewed"),
        "{}",
        text(&refused.stderr)
    );
    let plan = text(&sync(&machine, &[]).stdout);
    assert!(plan.contains("+ create web"), "{plan}");
}

#[test]
fn a_project_the_file_no_longer_lists_is_reported_and_never_deleted() {
    let machine = Machine::new();
    write_factory(&machine, &local(&[("web", "WEB")]));
    let plan = text(&sync(&machine, &[]).stdout);
    sync(&machine, &["--apply", &fingerprint(&plan)]);
    write_factory(&machine, &local(&[("api", "API")]));
    let shown = text(&sync(&machine, &[]).stdout);
    assert!(shown.contains("+ create api"), "{shown}");
    assert!(shown.contains("web"), "{shown}");
    assert!(shown.contains("left as it is"), "{shown}");
    assert!(!shown.contains("delete"), "{shown}");
}

#[test]
fn adopt_forget_and_confirm_deletes_are_gone() {
    let machine = Machine::new();
    for args in [
        vec!["adopt", "project", "web", "id"],
        vec!["forget", "project", "web"],
        vec!["sync", "--apply", "x", "--confirm-deletes"],
    ] {
        let run = machine.run(&args, "");
        assert_eq!(run.status.code(), Some(2), "{args:?}");
    }
}

#[test]
fn a_missing_file_is_one_clear_error() {
    let machine = Machine::new();
    let run = sync(&machine, &[]);
    assert_eq!(run.status.code(), Some(1));
    assert!(
        text(&run.stderr).contains("not found"),
        "{}",
        text(&run.stderr)
    );
}

#[test]
fn a_remote_orchestrator_gets_the_projects_with_the_keychain_token() {
    let machine = Machine::new();
    let dir = tempfile::tempdir().unwrap();
    let server = Server::start(&machine, dir.path(), &[]);
    write_factory(
        &machine,
        &factory(
            &format!("mode: remote\n  url: {}", server.url),
            &[("web", "WEB")],
        ),
    );
    let login = machine.run(&["login", "--token-stdin"], &format!("{}\n", server.admin));
    assert_eq!(login.status.code(), Some(0), "{}", text(&login.stderr));
    let plan = machine.run(&["sync"], "");
    let shown = text(&plan.stdout);
    assert_eq!(plan.status.code(), Some(0), "{}", text(&plan.stderr));
    assert!(shown.contains("contacting 127.0.0.1:"), "{shown}");
    assert!(!shown.contains(&server.admin));
    let applied = machine.run(&["sync", "--apply", &fingerprint(&shown)], "");
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let client = UserClient::new(&server.url, &server.admin).unwrap();
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let projects = runtime.block_on(client.projects()).unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].name, "web");
    assert_eq!(projects[0].key_prefix.as_str(), "WEB");
}

#[test]
fn a_remote_orchestrator_without_a_token_says_how_to_log_in() {
    let machine = Machine::new();
    write_factory(
        &machine,
        &factory("mode: remote\n  url: http://127.0.0.1:9", &[("web", "WEB")]),
    );
    let run = machine.run(&["sync"], "");
    assert_eq!(run.status.code(), Some(1));
    let said = text(&run.stderr);
    assert!(said.contains("fogon login"), "{said}");
    assert!(said.contains("FOGON_ORCHESTRATOR_TOKEN"), "{said}");
}

// ---- T2.4c: sync is a client of the agent API (D139)

/// A remote orchestrator the machine is logged in to, with `projects` in its `factory.yaml`.
struct Remote {
    machine: Machine,
    server: Server,
    dir: tempfile::TempDir,
}

impl Remote {
    fn start(projects: &[(&str, &str)]) -> Self {
        let machine = Machine::new();
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(&machine, dir.path(), &[]);
        let remote = Self {
            machine,
            server,
            dir,
        };
        remote.write(&remote.factory(projects, ""));
        let login = remote.machine.run(
            &["login", "--token-stdin"],
            &format!("{}\n", remote.server.admin),
        );
        assert_eq!(login.status.code(), Some(0), "{}", text(&login.stderr));
        remote
    }

    /// `extra` goes into the `default` agent profile (`    model: opus\n`).
    fn factory(&self, projects: &[(&str, &str)], extra: &str) -> String {
        factory(
            &format!("mode: remote\n  url: {}", self.server.url),
            projects,
        )
        .replace(
            "    provider: claude-code\nprojects:",
            &format!("    provider: claude-code\n{extra}projects:"),
        )
    }

    fn write(&self, yaml: &str) {
        write_factory(&self.machine, yaml);
    }

    fn plan(&self) -> String {
        let plan = self.machine.run(&["sync"], "");
        assert_eq!(plan.status.code(), Some(0), "{}", text(&plan.stderr));
        text(&plan.stdout)
    }

    /// Plans, then applies the plan; returns the output of the apply.
    fn apply(&self) -> String {
        let plan = self.plan();
        let applied = self
            .machine
            .run(&["sync", "--apply", &fingerprint(&plan)], "");
        assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
        text(&applied.stdout)
    }

    fn client(&self) -> UserClient {
        UserClient::new(&self.server.url, &self.server.admin).unwrap()
    }

    fn with_token(&self, args: &[&str]) -> std::process::Output {
        let mut all = args.to_vec();
        all.extend_from_slice(&["--orchestrator", &self.server.url, "--token-stdin"]);
        self.machine.run(&all, &format!("{}\n", self.server.admin))
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Runtime::new().unwrap().block_on(future)
}

#[test]
fn sync_creates_the_agent_of_the_legacy_profile_and_makes_it_the_default_of_its_projects() {
    let remote = Remote::start(&[("web", "WEB"), ("api", "API")]);
    let plan = remote.plan();
    assert!(plan.contains("+ create default"), "{plan}");
    let applied = remote.apply();
    assert!(applied.contains("create agent default"), "{applied}");
    let client = remote.client();
    let agents = block_on(client.agents()).unwrap();
    let names: Vec<_> = agents.iter().map(|agent| agent.name.to_string()).collect();
    assert_eq!(names, ["default"], "one agent per legacy profile in use");
    for project in block_on(client.projects()).unwrap() {
        assert_eq!(
            project.default_agent.as_ref().map(ToString::to_string),
            Some("default".to_owned()),
            "{}",
            project.name
        );
        let assigned = block_on(client.project_agents(&project.name)).unwrap();
        assert_eq!(assigned.len(), 1, "{}", project.name);
        assert_eq!(assigned[0].name.as_str(), "default");
        // The rendered prompt is the project's, and the default agent's profile carries it.
        let prompt = project.profile.system_prompt.unwrap();
        assert!(
            prompt.contains(&format!("project \"{}\"", project.name)),
            "{prompt}"
        );
    }
    // A second sync is a no-op.
    assert!(remote.plan().contains("No changes."));
}

#[test]
fn an_agent_edited_through_the_api_survives_a_resync() {
    let remote = Remote::start(&[("web", "WEB")]);
    remote.apply();
    let client = remote.client();
    let mut agent = block_on(client.agents()).unwrap().remove(0);
    agent.instructions = "Edited in the app.".to_owned();
    agent.max_parallel_runs = Some(4);
    agent.talk.enabled = !agent.talk.enabled;
    block_on(client.edit_agent(&agent)).unwrap();
    let plan = remote.plan();
    assert!(plan.contains("No changes."), "{plan}");
    let kept = block_on(client.agents()).unwrap().remove(0);
    assert_eq!(kept.instructions, "Edited in the app.");
    assert_eq!(kept.max_parallel_runs, Some(4));
    assert_eq!(kept.talk.enabled, agent.talk.enabled);
}

#[test]
fn a_model_in_the_legacy_profile_reaches_the_agent_and_the_note_names_it() {
    let remote = Remote::start(&[("web", "WEB")]);
    remote.apply();
    remote.write(&remote.factory(&[("web", "WEB")], "    model: sonnet\n"));
    let plan = remote.plan();
    assert!(plan.contains("~ update default"), "{plan}");
    assert!(plan.contains("model: (unset) → sonnet"), "{plan}");
    assert!(
        plan.contains("agent_profiles in factory.yaml are deprecated (D139): run `fogon export` and remove them; until then sync overwrites these fields of: default"),
        "{plan}"
    );
    remote.apply();
    let agent = block_on(remote.client().agents()).unwrap().remove(0);
    assert_eq!(agent.profile.model.as_deref(), Some("sonnet"));
    assert!(remote.plan().contains("No changes."));
}

#[test]
fn an_export_after_sync_applies_as_a_no_op() {
    let remote = Remote::start(&[("web", "WEB"), ("api", "API")]);
    remote.apply();
    let exported = remote.with_token(&["export", "--workspace", "default"]);
    assert_eq!(
        exported.status.code(),
        Some(0),
        "{}",
        text(&exported.stderr)
    );
    let file = remote.dir.path().join("exported.yaml");
    fs::write(&file, text(&exported.stdout)).unwrap();
    let applied = remote.with_token(&["apply", "-f", file.to_str().unwrap()]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    assert!(
        text(&applied.stdout).contains("No changes."),
        "{}",
        text(&applied.stdout)
    );
    // And sync still has nothing to do after the apply.
    assert!(remote.plan().contains("No changes."));
}

#[test]
fn a_guided_legacy_profile_survives_the_export_that_migrates_it() {
    let remote = Remote::start(&[("web", "WEB")]);
    remote.write(&remote.factory(&[("web", "WEB")], "    harness: guided\n"));
    remote.apply();
    let exported = remote.with_token(&["export", "--workspace", "default"]);
    assert_eq!(
        exported.status.code(),
        Some(0),
        "{}",
        text(&exported.stderr)
    );
    assert!(
        text(&exported.stdout).contains("harness: \"guided\""),
        "{}",
        text(&exported.stdout)
    );
}
