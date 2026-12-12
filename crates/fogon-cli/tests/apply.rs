//! `fogon apply` and `fogon export` (D139): the declarative mode, through the binary against a
//! real server on a loopback port.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::too_many_lines,
    clippy::assert_is_empty
)] // test code may panic

mod support;

use fogon_core::work::application::CreateTicket;
use fogon_core::work::domain::{AgentName, AgentProfile, KeyPrefix, Origin, Project};
use fogon_orchestrator_client::UserClient;
use fogon_yaml::{parse_declared, render_declared};
use support::{Machine, Server, text};

struct Rig {
    machine: Machine,
    server: Server,
    dir: tempfile::TempDir,
}

impl Rig {
    fn start() -> Self {
        let machine = Machine::new();
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(&machine, dir.path(), &[]);
        Self {
            machine,
            server,
            dir,
        }
    }

    fn with(&self, command: &str, args: &[&str]) -> std::process::Output {
        let mut all = vec![command];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--orchestrator", &self.server.url, "--token-stdin"]);
        self.machine.run(&all, &format!("{}\n", self.server.admin))
    }

    fn apply(&self, file: &str, extra: &[&str]) -> std::process::Output {
        let path = self.dir.path().join("apply.yaml");
        std::fs::write(&path, file).unwrap();
        let mut args = vec!["-f", path.to_str().unwrap()];
        args.extend_from_slice(extra);
        self.with("apply", &args)
    }

    fn export(&self) -> String {
        let out = self.with("export", &["--workspace", "default"]);
        assert_eq!(out.status.code(), Some(0), "{}", text(&out.stderr));
        text(&out.stdout)
    }

    fn client(&self) -> UserClient {
        UserClient::new(&self.server.url, &self.server.admin).unwrap()
    }
}

fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(future)
}

const FILE: &str = r"schema: 1
workspace: default
agents:
  - name: reviewer
    template: generic
    instructions: |
      Review pull requests with care.
      Never merge.
    profile:
      provider: claude-code
      model: opus
      effort: high
      limits:
        minutes: 45
    skills: []
    max_parallel_runs: 2
    talk:
      enabled: true
  - name: dev
    template: generic
    instructions: Build the ticket.
    profile:
      provider: claude-code
    skills: []
    talk:
      enabled: false
projects:
  - name: shop
    key_prefix: SHOP
    repos:
      - url: https://github.com/acme/shop
        home: true
      - url: https://github.com/acme/shop-api
    max_concurrent_runs: 2
    default_agent: dev
    agents: [dev, reviewer]
";

fn canonical(file: &str) -> String {
    render_declared(&parse_declared("test", file).unwrap())
}

#[test]
fn a_file_creates_agents_a_project_its_assignments_and_its_default_and_export_returns_it() {
    let rig = Rig::start();
    let applied = rig.apply(FILE, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let out = text(&applied.stdout);
    assert!(out.contains("+ create dev"), "{out}");
    assert!(out.contains("+ create reviewer"), "{out}");
    assert!(out.contains("+ create shop"), "{out}");
    assert!(out.contains("Applied 4 changes."), "{out}");
    assert!(!out.contains(&rig.server.admin) && !text(&applied.stderr).contains(&rig.server.admin));

    // What the orchestrator has is what the file says.
    let client = rig.client();
    let projects = block_on(client.projects()).unwrap();
    assert_eq!(
        projects[0].default_agent,
        Some(AgentName::new("dev").unwrap())
    );
    assert_eq!(projects[0].max_concurrent_runs, 2);
    let assigned = block_on(client.project_agents("shop")).unwrap();
    assert_eq!(assigned.len(), 2);
    let reviewer = block_on(client.agent(&AgentName::new("reviewer").unwrap())).unwrap();
    assert_eq!(reviewer.profile.model.as_deref(), Some("opus"));
    assert_eq!(reviewer.profile.limits_minutes, Some(45));
    assert_eq!(reviewer.max_parallel_runs, Some(2));
    assert_eq!(reviewer.template.as_deref(), Some("generic"));
    let dev = block_on(client.agent(&AgentName::new("dev").unwrap())).unwrap();
    assert_eq!(dev.max_parallel_runs, None, "the file leaves the cap unset");

    // The export is the file, in canonical order.
    assert_eq!(rig.export(), canonical(FILE));
}

#[test]
fn applying_twice_changes_nothing_the_second_time() {
    let rig = Rig::start();
    assert_eq!(rig.apply(FILE, &[]).status.code(), Some(0));
    let before = block_on(rig.client().agents()).unwrap();

    let again = rig.apply(FILE, &[]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    let out = text(&again.stdout);
    assert!(
        out.contains("No changes. The orchestrator matches the file."),
        "{out}"
    );
    assert!(!out.contains("Applied"), "{out}");
    // Nothing was written: the agents are the same down to their timestamps.
    assert_eq!(block_on(rig.client().agents()).unwrap(), before);
}

#[test]
fn applying_an_export_is_a_no_op_and_writes_nothing() {
    let rig = Rig::start();
    block_on(rig.client().apply_project(&Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    )))
    .unwrap();
    let exported = rig.export();
    assert!(exported.contains("name: \"fogon-agent\""), "{exported}");
    assert!(exported.contains("schema: 1"));
    let agents_before = block_on(rig.client().agents()).unwrap();
    let projects_before = block_on(rig.client().projects()).unwrap();

    let applied = rig.apply(&exported, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    assert!(
        text(&applied.stdout).contains("No changes"),
        "{}",
        text(&applied.stdout)
    );
    assert_eq!(block_on(rig.client().agents()).unwrap(), agents_before);
    assert_eq!(block_on(rig.client().projects()).unwrap(), projects_before);
    // And exporting again gives the same text.
    assert_eq!(rig.export(), exported);
}

#[test]
fn an_agent_edited_through_the_api_comes_back_in_the_export() {
    let rig = Rig::start();
    assert_eq!(rig.apply(FILE, &[]).status.code(), Some(0));
    let client = rig.client();
    let mut agent = block_on(client.agent(&AgentName::new("dev").unwrap())).unwrap();
    agent.instructions = "Edited in the app.".to_owned();
    agent.profile.model = Some("haiku".to_owned());
    block_on(client.edit_agent(&agent)).unwrap();

    let exported = rig.export();
    assert!(
        exported.contains("instructions: \"Edited in the app.\""),
        "{exported}"
    );
    assert!(exported.contains("model: \"haiku\""), "{exported}");
    // The export is a no-op, and the file from before is not: it would undo the edit.
    let noop = rig.apply(&exported, &[]);
    assert!(
        text(&noop.stdout).contains("No changes"),
        "{}",
        text(&noop.stdout)
    );
    let undo = rig.apply(FILE, &["--dry-run"]);
    let plan = text(&undo.stdout);
    assert!(plan.contains("~ update dev"), "{plan}");
    assert!(plan.contains("model: haiku → (unset)"), "{plan}");
}

#[test]
fn a_dry_run_prints_the_plan_and_writes_nothing() {
    let rig = Rig::start();
    let planned = rig.apply(FILE, &["--dry-run"]);
    assert_eq!(planned.status.code(), Some(0), "{}", text(&planned.stderr));
    let out = text(&planned.stdout);
    assert!(out.contains("+ create dev"), "{out}");
    assert!(out.contains("+ assign reviewer → shop"), "{out}");
    assert!(out.contains("Plan fingerprint: "), "{out}");
    assert!(!out.contains("Applied"), "{out}");
    assert!(block_on(rig.client().agents()).unwrap().is_empty());
    assert!(block_on(rig.client().projects()).unwrap().is_empty());
}

#[test]
fn a_changed_file_is_applied_in_order_and_only_what_differs() {
    let rig = Rig::start();
    assert_eq!(rig.apply(FILE, &[]).status.code(), Some(0));
    let changed = FILE
        .replace("model: opus", "model: sonnet")
        .replace("max_concurrent_runs: 2", "max_concurrent_runs: 3")
        .replace("default_agent: dev", "default_agent: reviewer")
        .replace("agents: [dev, reviewer]", "agents: [reviewer]");
    let applied = rig.apply(&changed, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let out = text(&applied.stdout);
    assert!(out.contains("~ update reviewer"), "{out}");
    assert!(out.contains("max_concurrent_runs: 2 → 3"), "{out}");
    assert!(out.contains("- unassign dev from shop"), "{out}");
    assert!(!out.contains("update dev"), "{out}");
    let agents_at = out.find("Agents").unwrap();
    let projects_at = out.find("Projects").unwrap();
    let assignments_at = out.find("Assignments").unwrap();
    assert!(
        agents_at < projects_at && projects_at < assignments_at,
        "{out}"
    );
    assert_eq!(rig.export(), canonical(&changed));
    // Nothing was deleted: dev is still an agent of the workspace.
    assert_eq!(block_on(rig.client().agents()).unwrap().len(), 2);
}

#[test]
fn a_key_prefix_change_on_a_project_with_tickets_is_blocked_and_writes_nothing() {
    let rig = Rig::start();
    assert_eq!(rig.apply(FILE, &[]).status.code(), Some(0));
    block_on(rig.client().create_ticket(&CreateTicket {
        project: "shop".to_owned(),
        title: "A ticket".to_owned(),
        description: String::new(),
        origin: Origin::Cli,
        send_to_work: false,
    }))
    .unwrap();
    let before = block_on(rig.client().agents()).unwrap();
    let blocked = rig.apply(
        &FILE
            .replace("SHOP", "STORE")
            .replace("model: opus", "model: haiku"),
        &[],
    );
    assert_eq!(blocked.status.code(), Some(1));
    assert!(
        text(&blocked.stdout).contains("has tickets"),
        "{}",
        text(&blocked.stdout)
    );
    assert_eq!(
        block_on(rig.client().agents()).unwrap(),
        before,
        "nothing was written"
    );
}

#[test]
fn a_file_that_is_not_valid_or_names_another_workspace_is_refused_before_anything_is_sent() {
    let rig = Rig::start();
    let typo = rig.apply(&FILE.replace("max_parallel_runs", "max_parallel_run"), &[]);
    assert_eq!(typo.status.code(), Some(2), "{}", text(&typo.stderr));
    assert!(
        text(&typo.stderr).contains("max_parallel_run"),
        "{}",
        text(&typo.stderr)
    );
    let no_schema = rig.apply(&FILE.replace("schema: 1\n", ""), &[]);
    assert_eq!(no_schema.status.code(), Some(2));
    let other = rig.apply(FILE, &["--workspace", "elsewhere"]);
    assert_eq!(other.status.code(), Some(2), "{}", text(&other.stderr));
    assert!(text(&other.stderr).contains("not the workspace of the file"));
    let missing = rig.with("apply", &["-f", "/nonexistent/apply.yaml"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(block_on(rig.client().agents()).unwrap().is_empty());
}

#[test]
fn export_goes_to_a_file_with_o_and_the_operator_must_name_the_workspace() {
    let rig = Rig::start();
    assert_eq!(rig.apply(FILE, &[]).status.code(), Some(0));
    let target = rig.dir.path().join("export.yaml");
    let written = rig.with(
        "export",
        &["--workspace", "default", "-o", target.to_str().unwrap()],
    );
    assert_eq!(written.status.code(), Some(0), "{}", text(&written.stderr));
    assert!(text(&written.stdout).is_empty());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), canonical(FILE));
    // The operator sees every workspace, so without --workspace there is nothing to pick from.
    block_on(rig.client().create_workspace("other")).unwrap();
    let ambiguous = rig.with("export", &[]);
    assert_eq!(ambiguous.status.code(), Some(1));
    assert!(text(&ambiguous.stderr).contains("--workspace"));
}

const GUARDED: &str = r#"schema: 1
workspace: default
agents:
  - name: dev
    template: generic
    instructions: Build the ticket.
    profile:
      provider: claude-code
    skills: []
    talk:
      enabled: false
    guardrails:
      commands:
        deny: ["rm -rf", "git push --force"]
      network:
        allow: ["github.com", "*.crates.io"]
      limits:
        minutes: 60
      pr:
        max_lines: 400
        protected_paths: [".github/**"]
      before_done: ["make check"]
projects:
  - name: shop
    key_prefix: SHOP
    repos:
      - url: https://github.com/acme/shop
        home: true
    max_concurrent_runs: 1
    default_agent: dev
    agents: [dev]
    guardrails:
      commands:
        deny: ["npm publish"]
      limits:
        tokens: 800000
"#;

#[test]
fn guardrails_are_applied_stored_and_exported_back() {
    let rig = Rig::start();
    let applied = rig.apply(GUARDED, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));

    let client = rig.client();
    let dev = block_on(client.agent(&AgentName::new("dev").unwrap())).unwrap();
    assert_eq!(dev.guardrails.limits.minutes, Some(60));
    assert_eq!(dev.guardrails.commands.deny.len(), 2);
    assert_eq!(dev.guardrails.pr.max_lines, Some(400));
    let projects = block_on(client.projects()).unwrap();
    assert_eq!(projects[0].guardrails.limits.tokens, Some(800_000));

    // The export is the file (in canonical order) and applying it again changes nothing.
    let exported = rig.export();
    assert_eq!(exported, canonical(GUARDED));
    assert!(exported.contains("guardrails:"), "{exported}");
    let again = rig.apply(&exported, &[]);
    assert!(
        text(&again.stdout).contains("No changes"),
        "{}",
        text(&again.stdout)
    );

    // A bad value is refused before anything is sent, naming the field and the value.
    let bad = GUARDED.replace("\"github.com\"", "\"https://github.com/x\"");
    let refused = rig.apply(&bad, &[]);
    assert_ne!(refused.status.code(), Some(0));
    let message = text(&refused.stderr);
    assert!(message.contains("guardrails.network.allow[0]"), "{message}");
    assert!(message.contains("https://github.com/x"), "{message}");
}

#[test]
fn the_sandbox_image_is_applied_exported_back_changed_and_cleared_by_leaving_it_out() {
    let rig = Rig::start();
    let with_image = FILE.replace(
        "  - name: dev\n    template: generic",
        "  - name: dev\n    sandbox:\n      image: fogon-sandbox:gpu\n    template: generic",
    );
    let applied = rig.apply(&with_image, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let dev = block_on(rig.client().agent(&AgentName::new("dev").unwrap())).unwrap();
    assert_eq!(dev.sandbox_image.as_deref(), Some("fogon-sandbox:gpu"));

    // The export carries it, and applying the export changes nothing.
    let exported = rig.export();
    assert_eq!(exported, canonical(&with_image));
    assert!(
        exported.contains("    sandbox:\n      image: \"fogon-sandbox:gpu\"\n"),
        "{exported}"
    );
    let again = rig.apply(&exported, &[]);
    assert!(
        text(&again.stdout).contains("No changes"),
        "{}",
        text(&again.stdout)
    );

    // Another image is a change that names the field.
    let other = with_image.replace("fogon-sandbox:gpu", "team/img:2");
    let plan = rig.apply(&other, &["--dry-run"]);
    assert!(
        text(&plan.stdout).contains("sandbox.image"),
        "{}",
        text(&plan.stdout)
    );

    // A file that leaves it out goes back to the machine's image, and so does its export.
    let cleared = rig.apply(FILE, &[]);
    assert_eq!(cleared.status.code(), Some(0), "{}", text(&cleared.stderr));
    let dev = block_on(rig.client().agent(&AgentName::new("dev").unwrap())).unwrap();
    assert_eq!(dev.sandbox_image, None);
    assert!(!rig.export().contains("sandbox:"));
}

#[test]
fn mcp_servers_are_applied_exported_back_changed_and_cleared_by_leaving_them_out() {
    let rig = Rig::start();
    let servers = "    mcp_servers:\n      - name: \"acme\"\n        transport: stdio\n        command: \"npx\"\n        args:\n          - \"-y\"\n        install: \"npm i -g acme\"\n        secrets:\n          - \"ACME_TOKEN\"\n        tools:\n          - \"search\"\n";
    let with = FILE.replace(
        "  - name: dev\n    template: generic",
        &format!("  - name: dev\n{servers}    template: generic"),
    );
    let applied = rig.apply(&with, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    let dev = block_on(rig.client().agent(&AgentName::new("dev").unwrap())).unwrap();
    assert_eq!(dev.mcp_servers.len(), 1);
    assert_eq!(dev.mcp_servers[0].name, "acme");

    // The export carries them, and applying the export changes nothing.
    let exported = rig.export();
    assert_eq!(exported, canonical(&with));
    assert!(exported.contains(servers), "{exported}");
    let again = rig.apply(&exported, &[]);
    assert!(
        text(&again.stdout).contains("No changes"),
        "{}",
        text(&again.stdout)
    );

    // A wider tools list is a change that names the field.
    let wider = with.replace("- \"search\"", "- \"search\"\n          - \"write\"");
    let plan = rig.apply(&wider, &["--dry-run"]);
    assert!(
        text(&plan.stdout).contains("mcp_servers"),
        "{}",
        text(&plan.stdout)
    );

    // `fogon` is always there: a file that declares it is refused whole.
    let fogon = with.replace("name: \"acme\"", "name: \"fogon\"");
    let refused = rig.apply(&fogon, &[]);
    assert_ne!(refused.status.code(), Some(0));
    assert!(
        text(&refused.stderr).contains("`fogon` is always present"),
        "{}",
        text(&refused.stderr)
    );

    // A file that leaves them out clears them, and so does its export.
    let cleared = rig.apply(FILE, &[]);
    assert_eq!(cleared.status.code(), Some(0), "{}", text(&cleared.stderr));
    let dev = block_on(rig.client().agent(&AgentName::new("dev").unwrap())).unwrap();
    assert!(dev.mcp_servers.is_empty());
    assert!(!rig.export().contains("mcp_servers"));
}

const WITH_TRIGGER: &str = r#"schema: 1
workspace: default
agents:
  - name: dev
    instructions: Build.
    profile:
      provider: claude-code
projects:
  - name: shop
    key_prefix: SHOP
    default_agent: dev
    agents: [dev]
triggers:
  - name: issues
    source: github
    agent: dev
    project: shop
    repos: [acme/shop]
    events: [issues.opened]
    title: "{{repo}} #{{number}}"
"#;

#[test]
fn triggers_apply_and_export_without_a_secret_and_a_second_apply_changes_nothing() {
    let rig = Rig::start();
    let applied = rig.apply(WITH_TRIGGER, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    assert!(
        text(&applied.stdout).contains("created trigger issues"),
        "{}",
        text(&applied.stdout)
    );
    let exported = rig.export();
    assert!(
        exported.contains("triggers:") && exported.contains("name: \"issues\""),
        "{exported}"
    );
    assert!(exported.contains("{{repo}} #{{number}}"), "{exported}");
    assert!(
        !exported.contains("fgw_") && !exported.contains("secret"),
        "{exported}"
    );
    let again = rig.apply(&exported, &["--dry-run"]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));
    assert!(
        text(&again.stdout).contains("No changes"),
        "{}",
        text(&again.stdout)
    );
    // The secret is the orchestrator's: rotating shows one and the export still has none.
    let rotated = rig.with("trigger", &["rotate-secret", "issues"]);
    assert_eq!(rotated.status.code(), Some(0), "{}", text(&rotated.stderr));
    let secret = text(&rotated.stdout);
    assert!(secret.starts_with("secret fgw_"), "{secret}");
    let after = rig.export();
    assert!(
        !after.contains(secret.trim_start_matches("secret ").trim()),
        "{after}"
    );
    assert_eq!(after, exported);
}

#[test]
fn a_file_without_triggers_still_applies_and_exports_as_before() {
    let rig = Rig::start();
    let plain = WITH_TRIGGER.split("triggers:").next().unwrap();
    let applied = rig.apply(plain, &[]);
    assert_eq!(applied.status.code(), Some(0), "{}", text(&applied.stderr));
    assert!(!rig.export().contains("triggers"));
}
