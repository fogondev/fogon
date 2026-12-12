//! `fogon agent` (D138, T2.4): create from a template, list, show, assign, the default, remove and
//! give a ticket to an agent, through the binary against a real server on a loopback port.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::too_many_lines)] // test code may panic

mod support;

use fogon_core::work::application::CreateTicket;
use fogon_core::work::domain::{AgentProfile, KeyPrefix, Origin, Project};
use fogon_orchestrator_client::UserClient;
use support::{Machine, Server, text};

struct Rig {
    machine: Machine,
    server: Server,
    _dir: tempfile::TempDir,
}

impl Rig {
    fn start() -> Self {
        let machine = Machine::new();
        let dir = tempfile::tempdir().unwrap();
        let server = Server::start(&machine, dir.path(), &[]);
        Self {
            machine,
            server,
            _dir: dir,
        }
    }

    /// `fogon agent <args>` as the operator, which acts as an administrator of every workspace.
    fn agent(&self, args: &[&str]) -> std::process::Output {
        let mut all = vec!["agent"];
        all.extend_from_slice(args);
        all.extend_from_slice(&["--orchestrator", &self.server.url, "--token-stdin"]);
        self.machine.run(&all, &format!("{}\n", self.server.admin))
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

fn apply_fogon(rig: &Rig) {
    block_on(rig.client().apply_project(&Project::new(
        "fogon",
        KeyPrefix::new("FOGO").unwrap(),
        AgentProfile::new("claude-code"),
    )))
    .unwrap();
}

fn names(out: &str) -> Vec<&str> {
    out.lines()
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

#[test]
fn an_agent_is_created_from_the_generic_template_listed_and_shown() {
    let rig = Rig::start();
    apply_fogon(&rig);

    let created = rig.agent(&["create", "reviewer"]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    assert!(text(&created.stderr).contains("created agent reviewer"));
    assert!(!text(&created.stderr).contains(&rig.server.admin));

    let listed = rig.agent(&["ls"]);
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    assert_eq!(names(&text(&listed.stdout)), ["fogon-agent", "reviewer"]);
    assert!(
        text(&listed.stdout).contains("generic"),
        "the template shows: {}",
        text(&listed.stdout)
    );

    let shown = rig.agent(&["show", "reviewer"]);
    assert_eq!(shown.status.code(), Some(0), "{}", text(&shown.stderr));
    let shown = text(&shown.stdout);
    assert!(shown.contains("name: reviewer"), "{shown}");
    assert!(shown.contains("template: generic"), "{shown}");
    assert!(shown.contains("provider: claude-code"), "{shown}");
    assert!(shown.contains("instructions:"), "{shown}");

    let missing = rig.agent(&["show", "nobody"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(text(&missing.stderr).contains("not found"));

    let templates = rig.agent(&["templates"]);
    assert_eq!(
        templates.status.code(),
        Some(0),
        "{}",
        text(&templates.stderr)
    );
    assert_eq!(names(&text(&templates.stdout)), ["generic"]);
}

#[test]
fn talk_model_effort_and_budget_are_set_at_creation_and_shown() {
    let rig = Rig::start();
    let created = rig.agent(&[
        "create",
        "talker",
        "--model",
        "opus",
        "--talk-model",
        "sonnet",
        "--talk-effort",
        "low",
        "--talk-budget",
        "50000",
    ]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let shown = text(&rig.agent(&["show", "talker"]).stdout);
    assert!(shown.contains("model: opus"), "{shown}");
    assert!(shown.contains("talk model: sonnet"), "{shown}");
    assert!(shown.contains("talk effort: low"), "{shown}");
    assert!(shown.contains("talk budget: 50000 tokens"), "{shown}");

    // Unset: the agent's own, and the default budget says so.
    rig.agent(&["create", "plain"]);
    let plain = text(&rig.agent(&["show", "plain"]).stdout);
    assert!(plain.contains("talk model: (the agent's own)"), "{plain}");
    assert!(plain.contains("talk effort: (the agent's own)"), "{plain}");
    assert!(
        plain.contains("talk budget: 200000 tokens (default)"),
        "{plain}"
    );

    let bad = rig.agent(&["create", "bad", "--talk-effort", "extreme"]);
    assert_eq!(bad.status.code(), Some(1), "{}", text(&bad.stderr));
    assert!(
        text(&bad.stderr).contains("talk.effort"),
        "{}",
        text(&bad.stderr)
    );
    let zero = rig.agent(&["create", "zero", "--talk-budget", "0"]);
    assert_eq!(zero.status.code(), Some(2), "{}", text(&zero.stderr));
}

#[test]
fn model_effort_and_instructions_replace_what_the_template_gives() {
    let rig = Rig::start();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("instructions.md");
    std::fs::write(&file, "Review security first.\n").unwrap();

    let created = rig.agent(&[
        "create",
        "tester",
        "--template",
        "generic",
        "--model",
        "opus",
        "--effort",
        "high",
        "--instructions-file",
        file.to_str().unwrap(),
    ]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let shown = text(&rig.agent(&["show", "tester"]).stdout);
    assert!(shown.contains("model: opus"), "{shown}");
    assert!(shown.contains("effort: high"), "{shown}");
    assert!(shown.contains("Review security first."), "{shown}");

    let unknown = rig.agent(&["create", "x", "--template", "nope"]);
    assert_eq!(unknown.status.code(), Some(1));
    assert!(text(&unknown.stderr).contains("template"));
    let taken = rig.agent(&["create", "tester"]);
    assert_eq!(taken.status.code(), Some(1));
    let bad = rig.agent(&["create", "Not Valid"]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
    let no_file = rig.agent(&["create", "y", "--instructions-file", "/nonexistent/file.md"]);
    assert_eq!(no_file.status.code(), Some(1));
    assert_eq!(text(&rig.agent(&["ls"]).stdout).lines().count(), 1);
}

#[test]
fn an_agent_is_assigned_made_the_default_and_removed_only_when_it_is_not() {
    let rig = Rig::start();
    apply_fogon(&rig);
    rig.agent(&["create", "reviewer"]);

    let assigned = rig.agent(&["assign", "reviewer", "fogon"]);
    assert_eq!(
        assigned.status.code(),
        Some(0),
        "{}",
        text(&assigned.stderr)
    );
    let on_project = rig.agent(&["ls", "--project", "fogon"]);
    assert_eq!(
        on_project.status.code(),
        Some(0),
        "{}",
        text(&on_project.stderr)
    );
    assert_eq!(
        names(&text(&on_project.stdout)),
        ["fogon-agent", "reviewer"]
    );
    // The default is marked.
    let line = text(&on_project.stdout);
    let default_line = line
        .lines()
        .find(|line| line.starts_with("fogon-agent"))
        .unwrap();
    assert!(default_line.contains("(default)"), "{line}");

    // The default agent cannot be removed or unassigned.
    let removed = rig.agent(&["rm", "fogon-agent"]);
    assert_eq!(removed.status.code(), Some(1));
    assert!(text(&removed.stderr).contains("the orchestrator refused"));
    let left = rig.agent(&["unassign", "fogon-agent", "fogon"]);
    assert_eq!(left.status.code(), Some(1));

    // Making another one the default frees it.
    let made = rig.agent(&["assign", "reviewer", "fogon", "--default"]);
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let after = text(&rig.agent(&["ls", "--project", "fogon"]).stdout);
    assert!(
        after
            .lines()
            .any(|line| line.starts_with("reviewer") && line.contains("(default)")),
        "{after}"
    );
    let unassigned = rig.agent(&["unassign", "fogon-agent", "fogon"]);
    assert_eq!(
        unassigned.status.code(),
        Some(0),
        "{}",
        text(&unassigned.stderr)
    );
    let removed = rig.agent(&["rm", "fogon-agent"]);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    assert_eq!(names(&text(&rig.agent(&["ls"]).stdout)), ["reviewer"]);
    let again = rig.agent(&["rm", "fogon-agent"]);
    assert_eq!(again.status.code(), Some(1));

    // A project that does not exist is not found.
    let nowhere = rig.agent(&["assign", "reviewer", "nothing"]);
    assert_eq!(nowhere.status.code(), Some(1));
    assert!(text(&nowhere.stderr).contains("not found"));
}

#[test]
fn a_ticket_is_given_to_an_agent_of_its_project() {
    let rig = Rig::start();
    apply_fogon(&rig);
    rig.agent(&["create", "reviewer"]);
    let ticket = block_on(rig.client().create_ticket(&CreateTicket {
        project: "fogon".to_owned(),
        title: "work".to_owned(),
        description: String::new(),
        origin: Origin::Cli,
        send_to_work: false,
    }))
    .unwrap()
    .ticket;
    let key = ticket.key.to_string();

    // Not assigned to the project yet.
    let refused = rig.agent(&["take", &key, "reviewer"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        text(&refused.stderr).contains("not assigned"),
        "{}",
        text(&refused.stderr)
    );

    rig.agent(&["assign", "reviewer", "fogon"]);
    let given = rig.agent(&["take", &key, "reviewer"]);
    assert_eq!(given.status.code(), Some(0), "{}", text(&given.stderr));
    assert!(text(&given.stderr).contains(&format!("{key} is now reviewer's")));
    let stored = block_on(rig.client().ticket(&ticket.key)).unwrap();
    assert_eq!(
        stored.agent.as_ref().map(ToString::to_string).as_deref(),
        Some("reviewer")
    );

    let bad = rig.agent(&["take", "nope", "reviewer"]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
}

#[test]
fn the_workspace_option_scopes_the_agents() {
    let rig = Rig::start();
    let made = rig.machine.run(
        &[
            "workspace",
            "create",
            "acme",
            "--orchestrator",
            &rig.server.url,
            "--token-stdin",
        ],
        &format!("{}\n", rig.server.admin),
    );
    assert_eq!(made.status.code(), Some(0), "{}", text(&made.stderr));
    let created = rig.agent(&["create", "builder", "--workspace", "acme"]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let acme = rig.agent(&["ls", "--workspace", "acme"]);
    assert_eq!(names(&text(&acme.stdout)), ["builder"]);
    // Default has none of acme's.
    let default = rig.agent(&["ls"]);
    assert!(
        text(&default.stdout).trim().is_empty(),
        "{}",
        text(&default.stdout)
    );
    let missing = rig.agent(&["ls", "--workspace", "nowhere"]);
    assert_eq!(missing.status.code(), Some(1));
    let bad = rig.agent(&["ls", "--workspace", "Bad Name"]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
}

#[test]
fn the_help_lists_the_agent_commands_and_the_rest_still_answers() {
    let rig = Rig::start();
    let help = rig.machine.run(&["agent", "--help"], "");
    assert_eq!(help.status.code(), Some(0));
    let help = text(&help.stdout);
    for command in [
        "ls",
        "show",
        "create",
        "rm",
        "templates",
        "assign",
        "unassign",
        "take",
        "update",
    ] {
        assert!(help.contains(command), "{command} in {help}");
    }
    // A command next to it is untouched.
    let listed = rig.machine.run(
        &[
            "workspace",
            "ls",
            "--orchestrator",
            &rig.server.url,
            "--token-stdin",
        ],
        &format!("{}\n", rig.server.admin),
    );
    assert_eq!(listed.status.code(), Some(0), "{}", text(&listed.stderr));
    assert!(text(&listed.stdout).contains("default"));
}

#[test]
fn a_member_token_creating_an_agent_is_told_it_is_not_allowed() {
    let rig = Rig::start();
    let member = block_on(rig.client().create_token("member", false)).unwrap();
    let output = rig.machine.run(
        &[
            "agent",
            "create",
            "sneaky",
            "--orchestrator",
            &rig.server.url,
            "--token-stdin",
        ],
        &format!("{}\n", member.token),
    );
    assert_eq!(output.status.code(), Some(1));
    let said = text(&output.stderr);
    assert!(
        said.contains("not allowed") && said.contains("ask an admin"),
        "{said}"
    );
    assert!(!said.contains("refused the token"), "{said}");
    assert!(!said.contains(&member.token));
}

#[test]
fn the_sandbox_image_is_set_at_creation_changed_cleared_and_shown() {
    let rig = Rig::start();
    // An agent with none shows the machine's image.
    assert_eq!(rig.agent(&["create", "plain"]).status.code(), Some(0));
    let plain = text(&rig.agent(&["show", "plain"]).stdout);
    assert!(plain.contains("sandbox image: (the machine's)"), "{plain}");

    let created = rig.agent(&["create", "gpu", "--sandbox-image", "fogon-sandbox:gpu"]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let shown = text(&rig.agent(&["show", "gpu"]).stdout);
    assert!(
        shown.contains("sandbox image: fogon-sandbox:gpu"),
        "{shown}"
    );

    let changed = rig.agent(&["update", "gpu", "--sandbox-image", "team/img:2"]);
    assert_eq!(changed.status.code(), Some(0), "{}", text(&changed.stderr));
    assert!(text(&changed.stderr).contains("updated agent gpu"));
    let shown = text(&rig.agent(&["show", "gpu"]).stdout);
    assert!(shown.contains("sandbox image: team/img:2"), "{shown}");
    // Everything else of the agent stays as it was.
    assert!(shown.contains("template: generic"), "{shown}");
    assert!(shown.contains("provider: claude-code"), "{shown}");

    let cleared = rig.agent(&["update", "gpu", "--clear-sandbox-image"]);
    assert_eq!(cleared.status.code(), Some(0), "{}", text(&cleared.stderr));
    let shown = text(&rig.agent(&["show", "gpu"]).stdout);
    assert!(shown.contains("sandbox image: (the machine's)"), "{shown}");
}

#[test]
fn a_bad_sandbox_image_or_an_update_that_names_nothing_is_refused() {
    let rig = Rig::start();
    for bad in ["two words", "--rm"] {
        let refused = rig.agent(&["create", "bad", &format!("--sandbox-image={bad}")]);
        assert_eq!(
            refused.status.code(),
            Some(2),
            "{bad}: {}",
            text(&refused.stderr)
        );
        assert!(
            text(&refused.stderr).contains("sandbox.image"),
            "{}",
            text(&refused.stderr)
        );
    }
    assert_eq!(
        rig.agent(&["show", "bad"]).status.code(),
        Some(1),
        "nothing was created"
    );
    rig.agent(&["create", "ok", "--sandbox-image", "a:1"]);
    let refused = rig.agent(&["update", "ok", "--sandbox-image", "b c"]);
    assert_eq!(refused.status.code(), Some(2), "{}", text(&refused.stderr));
    assert!(
        text(&refused.stderr).contains("sandbox.image"),
        "{}",
        text(&refused.stderr)
    );
    assert!(text(&rig.agent(&["show", "ok"]).stdout).contains("sandbox image: a:1"));
    // Naming nothing, or both, is a usage error.
    assert_eq!(rig.agent(&["update", "ok"]).status.code(), Some(2));
    let both = rig.agent(&[
        "update",
        "ok",
        "--sandbox-image",
        "x:1",
        "--clear-sandbox-image",
    ]);
    assert_eq!(both.status.code(), Some(2));
    let missing = rig.agent(&["update", "nobody", "--clear-sandbox-image"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(text(&missing.stderr).contains("not found"));
}

#[test]
fn the_harness_is_set_at_creation_changed_cleared_and_shown_without_touching_the_rest() {
    let rig = Rig::start();
    assert_eq!(rig.agent(&["create", "plain"]).status.code(), Some(0));
    let plain = text(&rig.agent(&["show", "plain"]).stdout);
    assert!(
        plain.contains("harness: (the profile's, else lean)"),
        "{plain}"
    );

    let created = rig.agent(&[
        "create",
        "small",
        "--harness",
        "guided",
        "--sandbox-image",
        "fogon-sandbox:gpu",
    ]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let shown = text(&rig.agent(&["show", "small"]).stdout);
    assert!(shown.contains("harness: guided"), "{shown}");

    let changed = rig.agent(&["update", "small", "--harness", "lean"]);
    assert_eq!(changed.status.code(), Some(0), "{}", text(&changed.stderr));
    let shown = text(&rig.agent(&["show", "small"]).stdout);
    assert!(shown.contains("harness: lean"), "{shown}");
    // Naming only the harness leaves the sandbox image (and the rest) as it was.
    assert!(
        shown.contains("sandbox image: fogon-sandbox:gpu"),
        "{shown}"
    );
    assert!(shown.contains("template: generic"), "{shown}");

    // And naming only the image leaves the harness.
    rig.agent(&["update", "small", "--sandbox-image", "team/img:2"]);
    let shown = text(&rig.agent(&["show", "small"]).stdout);
    assert!(shown.contains("harness: lean"), "{shown}");
    assert!(shown.contains("sandbox image: team/img:2"), "{shown}");

    let cleared = rig.agent(&["update", "small", "--clear-harness"]);
    assert_eq!(cleared.status.code(), Some(0), "{}", text(&cleared.stderr));
    let shown = text(&rig.agent(&["show", "small"]).stdout);
    assert!(
        shown.contains("harness: (the profile's, else lean)"),
        "{shown}"
    );
}

#[test]
fn mcp_servers_are_added_listed_shown_and_removed_and_fogon_is_always_there() {
    let rig = Rig::start();
    assert_eq!(rig.agent(&["create", "dev"]).status.code(), Some(0));
    let empty = text(&rig.agent(&["mcp", "ls", "dev"]).stdout);
    assert_eq!(empty.trim(), "fogon  (always present)", "{empty}");

    let added = rig.agent(&[
        "mcp",
        "add",
        "dev",
        "acme",
        "--command",
        "npx",
        "--arg",
        "-y",
        "--arg",
        "@acme/mcp",
        "--install",
        "npm i -g @acme/mcp",
        "--secret",
        "ACME_TOKEN",
        "--tool",
        "search",
        "--tool",
        "read",
    ]);
    assert_eq!(added.status.code(), Some(0), "{}", text(&added.stderr));
    assert!(text(&added.stderr).contains("added MCP server acme to agent dev"));
    let http = rig.agent(&[
        "mcp",
        "add",
        "dev",
        "docs",
        "--url",
        "https://docs.example.com/mcp",
        "--secret",
        "DOCS_KEY",
        "--tool",
        "read",
    ]);
    assert_eq!(http.status.code(), Some(0), "{}", text(&http.stderr));

    let listed = text(&rig.agent(&["mcp", "ls", "dev"]).stdout);
    assert!(listed.starts_with("fogon  (always present)\n"), "{listed}");
    assert!(
        listed.contains("acme  stdio npx -y @acme/mcp  secrets: ACME_TOKEN  tools: search, read"),
        "{listed}"
    );
    assert!(
        listed.contains("docs  http https://docs.example.com/mcp  secrets: DOCS_KEY  tools: read"),
        "{listed}"
    );
    let shown = text(&rig.agent(&["show", "dev"]).stdout);
    assert!(shown.contains("mcp servers: fogon, acme, docs"), "{shown}");

    // Adding a name again needs --replace: no silent widening of the tools.
    let again = rig.agent(&[
        "mcp",
        "add",
        "dev",
        "acme",
        "--command",
        "npx",
        "--tool",
        "delete",
    ]);
    assert_eq!(again.status.code(), Some(1), "{}", text(&again.stderr));
    assert!(
        text(&again.stderr).contains("already declared"),
        "{}",
        text(&again.stderr)
    );
    let replaced = rig.agent(&[
        "mcp",
        "add",
        "dev",
        "acme",
        "--command",
        "npx",
        "--tool",
        "delete",
        "--replace",
    ]);
    assert_eq!(
        replaced.status.code(),
        Some(0),
        "{}",
        text(&replaced.stderr)
    );
    assert!(
        text(&rig.agent(&["mcp", "ls", "dev"]).stdout).contains("acme  stdio npx  tools: delete")
    );

    let removed = rig.agent(&["mcp", "rm", "dev", "acme"]);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    let listed = text(&rig.agent(&["mcp", "ls", "dev"]).stdout);
    assert!(!listed.contains("acme"), "{listed}");
    let missing = rig.agent(&["mcp", "rm", "dev", "acme"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        text(&missing.stderr).contains("not declared"),
        "{}",
        text(&missing.stderr)
    );
}

#[test]
fn a_bad_harness_or_both_harness_flags_are_a_usage_error() {
    let rig = Rig::start();
    let bad = rig.agent(&["create", "bad", "--harness", "heavy"]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
    assert_eq!(rig.agent(&["show", "bad"]).status.code(), Some(1));
    rig.agent(&["create", "ok", "--harness", "guided"]);
    let both = rig.agent(&["update", "ok", "--harness", "lean", "--clear-harness"]);
    assert_eq!(both.status.code(), Some(2));
    assert!(text(&rig.agent(&["show", "ok"]).stdout).contains("harness: guided"));
}

#[test]
fn removing_or_declaring_fogon_is_refused_and_a_bad_server_is_refused_before_anything_is_sent() {
    let rig = Rig::start();
    rig.agent(&["create", "dev"]);
    let rm = rig.agent(&["mcp", "rm", "dev", "fogon"]);
    assert_eq!(rm.status.code(), Some(2), "{}", text(&rm.stderr));
    assert!(
        text(&rm.stderr).contains("`fogon` is always present"),
        "{}",
        text(&rm.stderr)
    );
    let add = rig.agent(&["mcp", "add", "dev", "fogon", "--command", "x"]);
    assert_eq!(add.status.code(), Some(2));
    assert!(text(&add.stderr).contains("`fogon` is always present"));
    for args in [
        vec!["mcp", "add", "dev", "x", "--url", "http://example.com/mcp"],
        vec!["mcp", "add", "dev", "x", "--command", "two words"],
        vec!["mcp", "add", "dev", "x", "--command", "a", "--tool", "*"],
        vec!["mcp", "add", "dev", "X", "--command", "a"],
        vec![
            "mcp",
            "add",
            "dev",
            "x",
            "--command",
            "a",
            "--secret",
            "FOGON_X",
        ],
        vec![
            "mcp",
            "add",
            "dev",
            "x",
            "--url",
            "https://a.example",
            "--install",
            "npm i",
        ],
    ] {
        let refused = rig.agent(&args);
        assert_eq!(
            refused.status.code(),
            Some(2),
            "{args:?}: {}",
            text(&refused.stderr)
        );
    }
    // Neither or both of a command and a URL is a usage error.
    assert_eq!(
        rig.agent(&["mcp", "add", "dev", "x"]).status.code(),
        Some(2)
    );
    assert_eq!(
        rig.agent(&[
            "mcp",
            "add",
            "dev",
            "x",
            "--command",
            "a",
            "--url",
            "https://a.example"
        ])
        .status
        .code(),
        Some(2)
    );
    assert_eq!(
        text(&rig.agent(&["mcp", "ls", "dev"]).stdout).trim(),
        "fogon  (always present)"
    );
}

#[test]
fn egress_hosts_are_allowed_listed_shown_and_removed_and_a_bad_one_is_refused() {
    let rig = Rig::start();
    assert_eq!(rig.agent(&["create", "dev"]).status.code(), Some(0));
    let empty = text(&rig.agent(&["egress", "ls", "dev"]).stdout);
    assert!(empty.contains("no additions"), "{empty}");

    let allowed = rig.agent(&[
        "egress",
        "allow",
        "dev",
        "Registry.Example.com",
        "*.cdn.example.org",
    ]);
    assert_eq!(allowed.status.code(), Some(0), "{}", text(&allowed.stderr));
    assert!(
        text(&allowed.stderr)
            .contains("allowed registry.example.com, *.cdn.example.org for agent dev")
    );
    // Allowing a host twice changes nothing.
    let again = rig.agent(&["egress", "allow", "dev", "registry.example.com"]);
    assert_eq!(again.status.code(), Some(0), "{}", text(&again.stderr));

    let listed = text(&rig.agent(&["egress", "ls", "dev"]).stdout);
    assert_eq!(
        listed.lines().collect::<Vec<_>>(),
        ["*.cdn.example.org", "registry.example.com"],
        "sorted, once each"
    );
    let shown = text(&rig.agent(&["show", "dev"]).stdout);
    assert!(
        shown.contains("egress additions: *.cdn.example.org, registry.example.com"),
        "{shown}"
    );
    // The rest of the agent is written back as it was.
    assert!(shown.contains("template: generic"), "{shown}");

    let removed = rig.agent(&["egress", "rm", "dev", "registry.example.com"]);
    assert_eq!(removed.status.code(), Some(0), "{}", text(&removed.stderr));
    let listed = text(&rig.agent(&["egress", "ls", "dev"]).stdout);
    assert_eq!(listed.lines().collect::<Vec<_>>(), ["*.cdn.example.org"]);
    let missing = rig.agent(&["egress", "rm", "dev", "registry.example.com"]);
    assert_ne!(missing.status.code(), Some(0));
    assert!(
        text(&missing.stderr).contains("not on the list"),
        "{}",
        text(&missing.stderr)
    );

    for bad in [
        "https://evil.example",
        "host.example:8080",
        "*.com",
        "two words",
        "--all",
    ] {
        let refused = rig.agent(&["egress", "allow", "dev", "--", bad]);
        assert_ne!(refused.status.code(), Some(0), "{bad}");
        assert!(!text(&refused.stderr).is_empty(), "{bad}");
    }
    let still = text(&rig.agent(&["egress", "ls", "dev"]).stdout);
    assert_eq!(
        still.lines().collect::<Vec<_>>(),
        ["*.cdn.example.org"],
        "nothing bad was kept"
    );
}

#[test]
fn can_create_is_set_at_creation_changed_cleared_and_shown_without_touching_the_rest() {
    let rig = Rig::start();
    assert_eq!(rig.agent(&["create", "plain"]).status.code(), Some(0));
    let plain = text(&rig.agent(&["show", "plain"]).stdout);
    assert!(
        plain.contains("can create: (the default of its level)"),
        "{plain}"
    );

    let created = rig.agent(&[
        "create",
        "architect",
        "--can-create",
        "workspace",
        "--harness",
        "guided",
    ]);
    assert_eq!(created.status.code(), Some(0), "{}", text(&created.stderr));
    let shown = text(&rig.agent(&["show", "architect"]).stdout);
    assert!(shown.contains("can create: workspace"), "{shown}");

    let changed = rig.agent(&["update", "architect", "--can-create", "projects"]);
    assert_eq!(changed.status.code(), Some(0), "{}", text(&changed.stderr));
    let shown = text(&rig.agent(&["show", "architect"]).stdout);
    assert!(shown.contains("can create: projects"), "{shown}");
    // Naming only can_create leaves the harness (and the rest) as it was.
    assert!(shown.contains("harness: guided"), "{shown}");

    // And naming only the harness leaves can_create.
    rig.agent(&["update", "architect", "--harness", "lean"]);
    let shown = text(&rig.agent(&["show", "architect"]).stdout);
    assert!(shown.contains("can create: projects"), "{shown}");

    let cleared = rig.agent(&["update", "architect", "--clear-can-create"]);
    assert_eq!(cleared.status.code(), Some(0), "{}", text(&cleared.stderr));
    let shown = text(&rig.agent(&["show", "architect"]).stdout);
    assert!(
        shown.contains("can create: (the default of its level)"),
        "{shown}"
    );
}

#[test]
fn a_bad_can_create_or_both_can_create_flags_are_a_usage_error() {
    let rig = Rig::start();
    let bad = rig.agent(&["create", "bad", "--can-create", "everywhere"]);
    assert_eq!(bad.status.code(), Some(2), "{}", text(&bad.stderr));
    assert_eq!(rig.agent(&["show", "bad"]).status.code(), Some(1));
    rig.agent(&["create", "ok", "--can-create", "projects"]);
    let both = rig.agent(&["update", "ok", "--can-create", "none", "--clear-can-create"]);
    assert_eq!(both.status.code(), Some(2));
    assert!(text(&rig.agent(&["show", "ok"]).stdout).contains("can create: projects"));
}
