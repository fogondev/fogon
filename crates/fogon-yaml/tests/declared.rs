//! The file of `fogon apply` and `fogon export` (D139): `schema: 1`, a workspace, its agents and
//! its projects.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::assert_is_empty
)] // test code may panic

use fogon_core::factory::application::{Declared, DeclaredAgent, DeclaredProject};
use fogon_core::work::domain::{
    AgentName, AgentProfile, CanCreate, CommandPattern, GuardScript, Guardrails, HostPattern,
    KeyPrefix, PathPattern, Repo, TalkConfig, Trigger, TriggerName, TriggerSource, WorkspaceName,
};
use fogon_yaml::{parse_declared, render_declared};

const FULL: &str = r"schema: 1
workspace: acme
agents:
  - name: reviewer
    template: generic
    instructions: |
      Review pull requests.

        Indented line.
    profile:
      provider: claude-code
      model: opus
      effort: high
      limits:
        minutes: 90
        tokens: 500000
      runtime: mac-mini
      label: fast
      retry_lost: true
    skills: [security, qa]
    max_parallel_runs: 2
    talk:
      enabled: true
  - name: dev
    instructions: Build things.
    profile:
      provider: claude-code
projects:
  - name: shop
    key_prefix: SHOP
    repos:
      - url: https://github.com/acme/shop
        home: true
      - url: https://github.com/acme/shop-api
    max_concurrent_runs: 3
    default_agent: dev
    agents: [reviewer, dev]
";

fn error(text: &str) -> String {
    parse_declared("apply.yaml", text).unwrap_err().to_string()
}

#[test]
fn a_file_has_the_schema_a_workspace_agents_and_projects() {
    let declared = parse_declared("apply.yaml", FULL).unwrap();
    assert_eq!(declared.workspace.as_str(), "acme");
    let reviewer = &declared.agents[0];
    assert_eq!(reviewer.name.as_str(), "reviewer");
    assert_eq!(reviewer.template.as_deref(), Some("generic"));
    assert_eq!(
        reviewer.instructions,
        "Review pull requests.\n\n  Indented line.\n"
    );
    assert_eq!(reviewer.profile.model.as_deref(), Some("opus"));
    assert_eq!(reviewer.profile.limits_minutes, Some(90));
    assert_eq!(reviewer.profile.limits_tokens, Some(500_000));
    assert_eq!(reviewer.profile.runtime.as_deref(), Some("mac-mini"));
    assert!(reviewer.profile.retry_lost);
    assert_eq!(reviewer.skills, ["security", "qa"]);
    assert_eq!(reviewer.max_parallel_runs, Some(2));
    assert!(reviewer.talk.enabled);
    let dev = &declared.agents[1];
    assert_eq!(dev.template, None);
    assert!(!dev.talk.enabled);
    let shop = &declared.projects[0];
    assert_eq!(shop.key_prefix.as_str(), "SHOP");
    assert_eq!(shop.repos.len(), 2);
    assert!(shop.repos[0].home && !shop.repos[1].home);
    assert_eq!(shop.max_concurrent_runs, Some(3));
    assert_eq!(shop.default_agent.as_ref().unwrap().as_str(), "dev");
    assert_eq!(shop.agents.as_ref().unwrap().len(), 2);
}

#[test]
fn the_version_is_required_and_only_one_is_known() {
    let no_schema = "workspace: acme\n";
    assert!(error(no_schema).contains("schema"), "{}", error(no_schema));
    let future = "schema: 2\nworkspace: acme\n";
    assert!(error(future).contains("unsupported schema"));
}

#[test]
fn the_workspace_is_required() {
    assert!(error("schema: 1\n").contains("workspace"));
}

#[test]
fn an_unknown_key_is_refused_at_every_level() {
    for text in [
        "schema: 1\nworkspace: acme\nagnets: []\n",
        "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile: {provider: claude-code}\n    unknown_field: x\n",
        "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile: {provider: claude-code, unknown_field: x}\n",
        "schema: 1\nworkspace: acme\nprojects:\n  - name: shop\n    key_prefix: SHOP\n    default_agnet: dev\n",
        "schema: 1\nworkspace: acme\nprojects:\n  - name: shop\n    key_prefix: SHOP\n    repos:\n      - url: x\n        unknown_field: true\n",
        // The rendered prompt is not part of the file (D133): sync owns it.
        "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile: {provider: claude-code, system_prompt: x}\n",
    ] {
        let message = error(text);
        assert!(!message.is_empty(), "{text}");
    }
}

#[test]
fn names_and_prefixes_are_checked_and_the_error_names_what_is_wrong() {
    let bad_agent = "schema: 1\nworkspace: acme\nagents:\n  - name: Dev Team\n    instructions: x\n    profile: {provider: claude-code}\n";
    assert!(error(bad_agent).contains("invalid agent name"));
    let bad_prefix = "schema: 1\nworkspace: acme\nprojects:\n  - name: shop\n    key_prefix: s\n";
    assert!(error(bad_prefix).contains("prefix"));
    let bad_workspace = "schema: 1\nworkspace: Acme!\n";
    assert!(!error(bad_workspace).is_empty());
}

#[test]
fn a_project_needs_its_key_prefix_and_an_agent_its_instructions_and_profile() {
    assert!(error("schema: 1\nworkspace: a\nprojects:\n  - name: shop\n").contains("key_prefix"));
    assert!(
        error("schema: 1\nworkspace: a\nagents:\n  - name: dev\n    profile: {provider: x}\n")
            .contains("instructions")
    );
    assert!(
        error("schema: 1\nworkspace: a\nagents:\n  - name: dev\n    instructions: x\n")
            .contains("profile")
    );
}

#[test]
fn what_the_file_may_leave_out_is_left_out() {
    let text = "schema: 1\nworkspace: acme\nprojects:\n  - name: shop\n    key_prefix: SHOP\n";
    let declared = parse_declared("apply.yaml", text).unwrap();
    let shop = &declared.projects[0];
    assert!(shop.repos.is_empty());
    assert_eq!(shop.max_concurrent_runs, None);
    assert_eq!(shop.default_agent, None);
    assert_eq!(shop.agents, None);
}

fn agent(instructions: &str) -> DeclaredAgent {
    DeclaredAgent {
        name: AgentName::new("dev").unwrap(),
        template: Some("generic".to_owned()),
        instructions: instructions.to_owned(),
        profile: AgentProfile::new("claude-code"),
        skills: vec!["qa".to_owned()],
        max_parallel_runs: None,
        talk: TalkConfig::default(),
        guardrails: Guardrails::default(),
        sandbox_image: None,
        mcp_servers: Vec::new(),
        harness: None,
        can_create: None,
    }
}

fn file(agents: Vec<DeclaredAgent>) -> Declared {
    Declared {
        workspace: WorkspaceName::new("acme").unwrap(),
        agents,
        projects: vec![DeclaredProject {
            name: "shop".to_owned(),
            key_prefix: KeyPrefix::new("SHOP").unwrap(),
            repos: vec![Repo {
                url: "https://github.com/acme/shop".to_owned(),
                home: true,
            }],
            max_concurrent_runs: Some(1),
            default_agent: Some(AgentName::new("dev").unwrap()),
            agents: Some(vec![AgentName::new("dev").unwrap()]),
            guardrails: None,
        }],
        triggers: Vec::new(),
    }
}

#[test]
fn what_is_rendered_reads_back_the_same() {
    let mut full = agent("Be careful.\n");
    full.profile.model = Some("opus".to_owned());
    full.profile.effort = Some("high".to_owned());
    full.profile.runtime = Some("mac".to_owned());
    full.profile.label = Some("gpu".to_owned());
    full.profile.retry_lost = true;
    full.profile.limits_minutes = Some(30);
    full.profile.limits_tokens = Some(9_000_000_000);
    full.max_parallel_runs = Some(4);
    full.talk.enabled = true;
    full.sandbox_image = Some("fogon-sandbox:gpu".to_owned());
    full.harness = Some("guided".to_owned());
    full.can_create = Some(CanCreate::Projects);
    let declared = file(vec![full]);
    let text = render_declared(&declared);
    assert_eq!(parse_declared("x", &text).unwrap(), declared, "{text}");
    // Rendering again gives the same text: an export is stable.
    let again = render_declared(&parse_declared("x", &text).unwrap());
    assert_eq!(again, text);
}

#[test]
fn instructions_of_any_shape_round_trip() {
    for instructions in [
        "",
        "one line",
        "one line\n",
        "two\nlines",
        "two\nlines\n",
        "trailing blank lines\n\n\n",
        "\nleading blank line",
        "  leading spaces\nsecond",
        "\tleading tab\nsecond",
        "line\n   \nwhitespace only line above",
        "tabs\tinside\nand \"quotes\" and \\ backslashes and # hashes: colons",
        "- looks like a list\n- another",
        "---\ndocument marker\n...\n",
        "crlf\r\nline",
        "control \u{7} char\nsecond",
        "line separator \u{2028} inside\nsecond",
        "unicode: señor ✓ 日本語\nsecond",
        "null\n",
        "true",
        "123",
        "key: value\n",
        "trailing space \nnext",
    ] {
        let declared = file(vec![agent(instructions)]);
        let text = render_declared(&declared);
        let back =
            parse_declared("x", &text).unwrap_or_else(|e| panic!("{instructions:?}: {e}\n{text}"));
        assert_eq!(back.agents[0].instructions, instructions, "{text}");
    }
}

#[test]
fn a_multi_line_instruction_is_a_block_so_the_file_reads_like_prose() {
    let text = render_declared(&file(vec![agent("First line.\nSecond line.\n")]));
    assert!(
        text.contains("instructions: |\n      First line.\n      Second line.\n"),
        "{text}"
    );
}

#[test]
fn an_export_starts_with_the_schema_and_lists_the_workspace() {
    let text = render_declared(&file(Vec::new()));
    assert!(
        text.contains("\nschema: 1\nworkspace: \"acme\"\n"),
        "{text}"
    );
    assert!(text.contains("agents: []\n"));
}

#[test]
fn a_hostile_file_is_bounded_like_every_other_yaml() {
    let big = format!(
        "schema: 1\nworkspace: acme\n# {}\n",
        "x".repeat(2 * 1024 * 1024)
    );
    assert!(parse_declared("x", &big).is_err());
    assert!(parse_declared("x", "schema: 1\nschema: 1\nworkspace: a\n").is_err());
}

fn guardrails() -> Guardrails {
    let mut g = Guardrails::default();
    g.commands.allow = vec![
        CommandPattern::new("cargo").unwrap(),
        CommandPattern::new("git").unwrap(),
    ];
    g.commands.deny = vec![CommandPattern::new("git push --force").unwrap()];
    g.network.allow = vec![
        HostPattern::new("*.crates.io").unwrap(),
        HostPattern::new("github.com").unwrap(),
    ];
    g.limits.minutes = Some(60);
    g.limits.tokens = Some(800_000);
    g.pr.max_lines = Some(400);
    g.pr.protected_paths = vec![PathPattern::new(".github/**").unwrap()];
    g.before_start = vec![GuardScript::new("make deps").unwrap()];
    g.before_done = vec![GuardScript::new("make check").unwrap()];
    g
}

#[test]
fn guardrails_of_agents_and_projects_round_trip_through_export() {
    let mut declared = file(vec![agent("Be careful.\n")]);
    declared.agents[0].guardrails = guardrails();
    declared.projects[0].guardrails = Some(guardrails());
    let text = render_declared(&declared);
    assert!(text.contains("guardrails:\n"), "{text}");
    assert!(text.contains("deny:\n"), "{text}");
    assert_eq!(parse_declared("x", &text).unwrap(), declared, "{text}");
    assert_eq!(
        render_declared(&parse_declared("x", &text).unwrap()),
        text,
        "an export is stable"
    );
}

#[test]
fn an_empty_project_guardrails_block_clears_and_a_missing_one_keeps() {
    let mut declared = file(vec![agent("x")]);
    declared.projects[0].guardrails = Some(Guardrails::default());
    let text = render_declared(&declared);
    assert!(text.contains("guardrails: {}"), "{text}");
    assert_eq!(parse_declared("x", &text).unwrap(), declared);
    let keep = render_declared(&file(vec![agent("x")]));
    assert!(!keep.contains("guardrails"), "{keep}");
    assert_eq!(
        parse_declared("x", &keep).unwrap().projects[0].guardrails,
        None
    );
}

#[test]
fn a_bad_guardrail_names_the_field_and_the_value() {
    let wrap = |block: &str| {
        format!(
            "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    guardrails:\n{block}"
        )
    };
    for (block, needle) in [
        (
            "      network:\n        allow: [\"ok.com\", \"https://evil.com/x\"]\n",
            "guardrails.network.allow[1]",
        ),
        (
            "      commands:\n        deny: [\"rm; ls\"]\n",
            "guardrails.commands.deny[0]",
        ),
        (
            "      limits:\n        minutes: 0\n",
            "guardrails.limits.minutes",
        ),
        (
            "      pr:\n        protected_paths: [\"../x\"]\n",
            "guardrails.pr.protected_paths[0]",
        ),
        (
            "      before_done: [\"a\\nb\"]\n",
            "guardrails.before_done[0]",
        ),
        ("      command: {}\n", "command"),
    ] {
        let error = parse_declared("apply.yaml", &wrap(block))
            .unwrap_err()
            .to_string();
        assert!(error.contains(needle), "{needle}: {error}");
    }
    let error = parse_declared(
        "apply.yaml",
        &wrap("      network:\n        allow: [\"https://evil.com/x\"]\n"),
    )
    .unwrap_err()
    .to_string();
    assert!(error.contains("https://evil.com/x"), "the value: {error}");
}

#[test]
fn each_part_of_the_guardrails_round_trips_alone() {
    type Part = Box<dyn Fn(&mut Guardrails)>;
    let parts: Vec<Part> = vec![
        Box::new(|g| g.pr.protected_paths = vec![PathPattern::new("Cargo.lock").unwrap()]),
        Box::new(|g| g.pr.max_lines = Some(10)),
        Box::new(|g| g.limits.tokens = Some(5)),
        Box::new(|g| g.limits.minutes = Some(5)),
        Box::new(|g| g.network.allow = vec![HostPattern::new("a.example.com").unwrap()]),
        Box::new(|g| g.commands.allow = vec![CommandPattern::new("make").unwrap()]),
        Box::new(|g| g.before_start = vec![GuardScript::new("a: b # c").unwrap()]),
        Box::new(|g| g.before_done = vec![GuardScript::new("\"quoted\" x").unwrap()]),
    ];
    for part in parts {
        let mut declared = file(vec![agent("x")]);
        part(&mut declared.agents[0].guardrails);
        let text = render_declared(&declared);
        assert_eq!(parse_declared("x", &text).unwrap(), declared, "{text}");
    }
}

#[test]
fn the_sandbox_image_of_an_agent_is_read_and_written_as_sandbox_image() {
    let text = "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    sandbox:\n      image: fogon-sandbox:gpu\n  - name: plain\n    instructions: x\n    profile:\n      provider: claude-code\n";
    let declared = parse_declared("apply.yaml", text).unwrap();
    assert_eq!(
        declared.agents[0].sandbox_image.as_deref(),
        Some("fogon-sandbox:gpu")
    );
    assert_eq!(declared.agents[1].sandbox_image, None);
    let rendered = render_declared(&declared);
    assert!(
        rendered.contains("    sandbox:\n      image: \"fogon-sandbox:gpu\"\n"),
        "{rendered}"
    );
    assert_eq!(
        rendered.matches("    sandbox:\n").count(),
        1,
        "an agent with none writes none"
    );
    assert_eq!(parse_declared("x", &rendered).unwrap(), declared);
}

#[test]
fn a_bad_sandbox_image_in_the_file_is_refused_naming_the_field() {
    for bad in ["two words", "--rm", "\"\"", "\"a\\tb\""] {
        let text = format!(
            "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    sandbox:\n      image: {bad}\n"
        );
        let message = error(&text);
        assert!(message.contains("sandbox.image"), "{bad}: {message}");
    }
    let unknown = "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    sandbox:\n      color: red\n";
    assert!(parse_declared("apply.yaml", unknown).is_err());
}

const MCP_FILE: &str = "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    mcp_servers:\n      - name: acme\n        transport: stdio\n        command: npx\n        args: [\"-y\", \"@acme/mcp\"]\n        install: npm i -g @acme/mcp\n        secrets: [ACME_TOKEN]\n        tools: [search]\n      - name: docs\n        transport: http\n        url: https://docs.example.com/mcp\n        tools: []\n  - name: plain\n    instructions: x\n    profile:\n      provider: claude-code\n";

#[test]
fn the_mcp_servers_of_an_agent_are_read_and_written_and_round_trip() {
    let declared = parse_declared("apply.yaml", MCP_FILE).unwrap();
    let servers = &declared.agents[0].mcp_servers;
    assert_eq!(servers.len(), 2);
    assert_eq!(servers[0].name, "acme");
    assert_eq!(servers[0].secrets[0].as_str(), "ACME_TOKEN");
    assert!(declared.agents[1].mcp_servers.is_empty());
    let rendered = render_declared(&declared);
    assert_eq!(
        rendered.matches("    mcp_servers:\n").count(),
        1,
        "{rendered}"
    );
    assert_eq!(
        parse_declared("x", &rendered).unwrap(),
        declared,
        "{rendered}"
    );
    assert_eq!(
        render_declared(&parse_declared("x", &rendered).unwrap()),
        rendered
    );
}

#[test]
fn a_bad_mcp_server_in_the_file_is_refused_naming_it() {
    let with = |server: &str| {
        format!(
            "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    mcp_servers:\n      - {server}\n"
        )
    };
    for (bad, needle) in [
        (
            "name: fogon\n        transport: http\n        url: https://a.example/",
            "`fogon` is always present",
        ),
        ("name: a\n        transport: stdio", "needs a command"),
        ("name: a\n        transport: http", "needs a url"),
        (
            "name: a\n        transport: http\n        url: http://a.example/",
            "must be https",
        ),
        (
            "name: a\n        transport: http\n        url: https://a.example/\n        command: x",
            "no command",
        ),
        (
            "name: A\n        transport: stdio\n        command: x",
            "name",
        ),
        (
            "name: a\n        transport: stdio\n        command: x\n        tools: [\"*\"]",
            "wildcard",
        ),
        (
            "name: a\n        transport: stdio\n        command: x\n        secrets: [FOGON_RUN]",
            "reserved",
        ),
        (
            "name: a\n        transport: stdio\n        command: x\n        color: red",
            "color",
        ),
    ] {
        let message = error(&with(bad));
        assert!(message.contains(needle), "{bad}: {message}");
    }
}

#[test]
fn the_harness_of_an_agent_is_read_written_and_checked() {
    let text = "schema: 1\nworkspace: acme\nagents:\n  - name: dev\n    instructions: x\n    profile:\n      provider: claude-code\n    harness: guided\n  - name: plain\n    instructions: x\n    profile:\n      provider: claude-code\n";
    let declared = parse_declared("x", text).unwrap();
    assert_eq!(declared.agents[0].harness.as_deref(), Some("guided"));
    assert_eq!(declared.agents[1].harness, None);
    let rendered = render_declared(&declared);
    assert!(rendered.contains("    harness: \"guided\"\n"), "{rendered}");
    assert_eq!(rendered.matches("harness:").count(), 1, "{rendered}");
    let bad = text.replace("harness: guided", "harness: heavy");
    let message = parse_declared("x", &bad).unwrap_err().to_string();
    assert!(message.contains("harness"), "{message}");
}

fn trigger(title: &str, body: &str) -> Trigger {
    Trigger::new(
        WorkspaceName::new("acme").unwrap(),
        TriggerName::new("issues").unwrap(),
        TriggerSource::Github,
        AgentName::new("dev").unwrap(),
        "shop",
        &["acme/shop".to_owned(), "acme/web".to_owned()],
        &["issues.opened".to_owned(), "pull_request".to_owned()],
        title,
        body,
        0,
    )
    .unwrap()
}

#[test]
fn triggers_round_trip_with_their_templates_and_the_file_has_no_secret_to_hold() {
    for (title, body) in [
        ("", ""),
        (
            "{{repo}} #{{number}}",
            "{{event}} by {{sender}}\n{{url}}\n\n{{text}}",
        ),
        (
            "quotes \" and \\ and # and: colons {{title}}",
            "one line {{url}}",
        ),
    ] {
        let mut declared = file(vec![agent("Be careful.\n")]);
        declared.triggers = vec![trigger(title, body)];
        let text = render_declared(&declared);
        assert!(text.contains("triggers:\n  - name: \"issues\""), "{text}");
        assert!(!text.contains("secret") && !text.contains("fgw_"), "{text}");
        assert_eq!(parse_declared("x", &text).unwrap(), declared, "{text}");
        let again = render_declared(&parse_declared("x", &text).unwrap());
        assert_eq!(again, text);
    }
}

#[test]
fn a_file_without_triggers_renders_and_reads_as_it_did() {
    let declared = file(vec![agent("x")]);
    let text = render_declared(&declared);
    assert!(!text.contains("triggers"), "{text}");
    assert!(parse_declared("x", &text).unwrap().triggers.is_empty());
}

#[test]
fn a_bad_trigger_is_refused_by_name_and_a_secret_key_is_an_unknown_key() {
    let head = "schema: 1\nworkspace: acme\ntriggers:\n  - name: t\n    source: github\n    agent: dev\n    project: shop\n";
    let refuse = |tail: &str| {
        parse_declared("x", &format!("{head}{tail}"))
            .unwrap_err()
            .to_string()
    };
    assert!(refuse("    events: []\n").contains("trigger t"));
    assert!(refuse("    events: [Issues]\n").contains("invalid event"));
    assert!(refuse("    events: [issues]\n    repos: [nope]\n").contains("owner/name"));
    assert!(refuse("    events: [issues]\n    title: \"{{nope}}\"\n").contains("nope"));
    assert!(refuse("    events: [issues]\n    secret: fgw_x\n").contains("secret"));
    let wrong_source = head.replace("github", "carrier-pigeon");
    assert!(parse_declared("x", &format!("{wrong_source}    events: [issues]\n")).is_err());
}

#[test]
fn can_create_of_an_agent_is_read_written_and_checked() {
    let text = "schema: 1\nworkspace: acme\nagents:\n  - name: architect\n    instructions: x\n    profile:\n      provider: claude-code\n    can_create: workspace\n  - name: plain\n    instructions: x\n    profile:\n      provider: claude-code\n";
    let declared = parse_declared("x", text).unwrap();
    assert_eq!(declared.agents[0].can_create, Some(CanCreate::Workspace));
    assert_eq!(declared.agents[1].can_create, None);
    let rendered = render_declared(&declared);
    assert!(
        rendered.contains("    can_create: \"workspace\"\n"),
        "{rendered}"
    );
    assert_eq!(rendered.matches("can_create:").count(), 1, "{rendered}");
    assert_eq!(parse_declared("x", &rendered).unwrap(), declared);
    let bad = text.replace("can_create: workspace", "can_create: everything");
    let message = parse_declared("x", &bad).unwrap_err().to_string();
    assert!(message.contains("can_create"), "{message}");
}
