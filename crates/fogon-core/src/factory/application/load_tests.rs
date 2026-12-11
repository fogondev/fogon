//! `load_factory` through its ports, with fakes.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::cell::RefCell;
use std::collections::HashMap;

use crate::shared::domain::Secret;

use super::*;
use crate::factory::domain::{
    AgentProfileDraft, Billing, Factory, FactoryDraft, HumanDraft, LimitsDraft, OrchestratorDraft,
    OrchestratorKind, PriceDraft, ProjectDraft, Provider, RepoDraft, RuntimeDraft, RuntimeKind,
    TokenSource,
};

const TOKEN: &str = "distinctive-token-value-42";

struct FakeSource(Result<FactoryDraft, FactorySourceError>);

impl FactorySource for FakeSource {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        self.0.clone()
    }
}

/// An environment that records every name it is asked for.
#[derive(Default)]
struct FakeEnv {
    vars: HashMap<String, String>,
    asked: RefCell<Vec<String>>,
}

impl FakeEnv {
    fn with(pairs: &[(&str, &str)]) -> Self {
        Self {
            vars: pairs
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            asked: RefCell::default(),
        }
    }

    /// The three variables of the example file.
    fn standard() -> Self {
        Self::with(&[
            ("MULTICA_URL", "https://multica.example.com"),
            ("MULTICA_API_TOKEN", TOKEN),
            ("MULTICA_WORKSPACE", "fogondev"),
        ])
    }
}

impl Environment for FakeEnv {
    fn var(&self, name: &str) -> Option<String> {
        self.asked.borrow_mut().push(name.to_owned());
        self.vars.get(name).cloned()
    }
}

fn profile(name: &str) -> AgentProfileDraft {
    AgentProfileDraft {
        name: name.into(),
        provider: "claude-code".into(),
        runtime: "local".into(),
        ..AgentProfileDraft::default()
    }
}

fn valid() -> FactoryDraft {
    FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".into(),
            url: "${MULTICA_URL}".into(),
            token: Some("${MULTICA_API_TOKEN}".into()),
            workspace: "${MULTICA_WORKSPACE}".into(),
        },
        providers: vec!["claude-code".into()],
        provider_billing: vec![],
        pricing: vec![],
        runtimes: vec![RuntimeDraft {
            name: "local".into(),
            kind: Some("host".into()),
            machine: None,
        }],
        allow: Vec::new(),
        agent_profiles: vec![profile("fast"), profile("frontier"), profile("small")],
        projects: vec![ProjectDraft {
            name: "fogon".into(),
            repos: vec![
                RepoDraft {
                    url: "https://github.com/fogondev/fogon".into(),
                    home: Some(true),
                },
                RepoDraft {
                    url: "https://github.com/fogondev/other".into(),
                    home: None,
                },
            ],
            agent_profile: Some("frontier".into()),
            done_criteria: Vec::new(),
            base_branch: None,
        }],
        human: Some(HumanDraft {
            language: Some("es-AR".into()),
        }),
        memory_repo: None,
        attribution: None,
        stack_commands: None,
        telemetry: None,
    }
}

fn load(draft: FactoryDraft, env: &FakeEnv) -> Result<Factory, LoadFactoryError> {
    load_factory(&FakeSource(Ok(draft)), env)
}

/// Every issue as `path: message`, and a check that the token never leaks.
fn issues(draft: FactoryDraft, env: &FakeEnv) -> Vec<String> {
    match load(draft, env) {
        Err(LoadFactoryError::Invalid(issues)) => {
            let lines: Vec<String> = issues.iter().map(ToString::to_string).collect();
            let all = format!("{lines:?}{issues:?}");
            assert!(!all.contains(TOKEN), "token leaked: {all}");
            lines
        }
        other => panic!("expected issues, got {other:?}"),
    }
}

fn only_issue(draft: FactoryDraft, env: &FakeEnv) -> String {
    let mut found = issues(draft, env);
    assert_eq!(found.len(), 1, "{found:?}");
    found.remove(0)
}

#[test]
fn a_valid_draft_loads_into_typed_parts() {
    let env = FakeEnv::standard();
    let factory = load(valid(), &env).unwrap();

    let orchestrator = factory.orchestrator();
    assert_eq!(orchestrator.kind(), OrchestratorKind::Multica);
    assert_eq!(orchestrator.url(), "https://multica.example.com");
    assert_eq!(
        orchestrator.token(),
        &TokenSource::Environment {
            variable: "MULTICA_API_TOKEN".into(),
            secret: Secret::new(TOKEN),
        }
    );
    assert_eq!(orchestrator.workspace(), "fogondev");
    assert_eq!(factory.providers(), [Provider::ClaudeCode]);
    assert_eq!(factory.runtimes()[0].kind, RuntimeKind::Host);
    assert_eq!(factory.runtimes()[0].name.as_str(), "local");
    let profiles = factory.agent_profiles();
    assert_eq!(profiles.len(), 3);
    assert_eq!(profiles[1].runtime.as_str(), "local");
    let project = &factory.projects()[0];
    assert_eq!(project.name.as_str(), "fogon");
    assert!(project.repos[0].home && !project.repos[1].home);
    assert_eq!(project.agent_profile.as_str(), "frontier");
    assert_eq!(project.base_branch, "develop");
    assert_eq!(factory.human().language.as_str(), "es-AR");
}

fn price_draft(model: &str, values: [Option<&str>; 4]) -> PriceDraft {
    let [input, output, cache_read, cache_write] = values.map(|v| v.map(str::to_owned));
    PriceDraft {
        model: model.into(),
        input,
        output,
        cache_read,
        cache_write,
    }
}

#[test]
fn billing_and_pricing_load_and_old_files_stay_valid() {
    let env = FakeEnv::standard();
    let old = load(valid(), &env).unwrap();
    assert_eq!(old.billing(Provider::ClaudeCode), Billing::Api);
    assert_eq!(old.pricing().len(), 0);

    let mut draft = valid();
    draft.provider_billing = vec![Some("subscription".into())];
    draft.pricing = vec![price_draft(
        "my-model",
        [Some("2"), Some("10.5"), Some("0.1"), Some("0.125")],
    )];
    let factory = load(draft, &env).unwrap();
    assert_eq!(factory.billing(Provider::ClaudeCode), Billing::Subscription);
    assert_eq!(factory.billing(Provider::Codex), Billing::Api);
    let (model, price) = &factory.pricing()[0];
    assert_eq!(model, "my-model");
    assert_eq!(
        (
            price.input,
            price.output,
            price.cache_read,
            price.cache_write
        ),
        (2_000_000, 10_500_000, 100_000, 125_000)
    );
}

#[test]
fn ac21_bad_billing_and_prices_fail_with_the_field_path() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.provider_billing = vec![Some("monthly".into())];
    assert!(only_issue(draft, &env).starts_with("providers[0].billing: unknown billing"));

    let cases: [([Option<&str>; 4], &str); 3] = [
        (
            [Some("1.1234567"), Some("1"), Some("1"), Some("1")],
            "pricing.\"m\".input: must have at most 6 decimal places",
        ),
        (
            [Some("1"), Some("-1"), Some("1"), Some("1")],
            "pricing.\"m\".output: must be a non-negative decimal number",
        ),
        (
            [Some("1"), Some("1"), Some("1"), None],
            "pricing.\"m\".cache_write: is required",
        ),
    ];
    for (values, expected) in cases {
        let mut draft = valid();
        draft.pricing = vec![price_draft("m", values)];
        assert_eq!(only_issue(draft, &env), expected);
    }
    let mut draft = valid();
    draft.pricing = vec![price_draft("a b", [Some("1"); 4])];
    assert!(only_issue(draft, &env).starts_with("pricing: model id"));
}

#[test]
fn omitted_optional_parts_take_their_defaults() {
    let mut draft = valid();
    draft.providers.clear();
    draft.runtimes.clear();
    draft.agent_profiles.clear();
    draft.projects.clear();
    draft.human = None;
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    assert!(factory.agent_profiles().is_empty() && factory.projects().is_empty());
    assert_eq!(factory.human().language.as_str(), "en");

    let mut draft = valid();
    draft.runtimes[0].kind = None;
    draft.human = Some(HumanDraft { language: None });
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    assert_eq!(factory.runtimes()[0].kind, RuntimeKind::Host);
    assert_eq!(factory.human().language.as_str(), "en");
}

#[test]
fn a_source_failure_is_passed_through() {
    let error = FactorySourceError::NotFound {
        location: "factory.yaml".into(),
    };
    let result = load_factory(&FakeSource(Err(error.clone())), &FakeEnv::standard());
    assert_eq!(result.unwrap_err(), LoadFactoryError::Source(error));
}

#[test]
fn broken_references_fail_with_the_field_path() {
    let env = FakeEnv::standard();

    let mut draft = valid();
    draft.agent_profiles[0].runtime = "remote".into();
    assert_eq!(
        only_issue(draft, &env),
        "agent_profiles[0].runtime: unknown runtime \"remote\" (declared runtimes: local)"
    );

    let mut draft = valid();
    draft.agent_profiles[2].provider = "codex".into();
    assert_eq!(
        only_issue(draft, &env),
        "agent_profiles[2].provider: provider 'codex' is not listed in providers"
    );
}

/// AC42: `base_branch` defaults to `develop`, and a bad branch name names the key.
#[test]
fn the_base_branch_defaults_and_is_validated() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.projects[0].base_branch = Some("release/1.x".into());
    assert_eq!(
        load(draft, &env).unwrap().projects()[0].base_branch,
        "release/1.x"
    );
    for bad in ["a..b", "-x", "x.lock", "a b", ""] {
        let mut draft = valid();
        draft.projects[0].base_branch = Some(bad.into());
        let found = only_issue(draft, &env);
        assert!(
            found.starts_with("projects[0].base_branch: "),
            "{bad:?}: {found}"
        );
    }
}

type Mutation = Box<dyn Fn(&mut FactoryDraft)>;

/// Applies each mutation to a valid draft and expects exactly the given issue.
fn check_cases(cases: Vec<(Mutation, &str)>) {
    let env = FakeEnv::standard();
    for (mutate, expected) in cases {
        let mut draft = valid();
        mutate(&mut draft);
        assert_eq!(only_issue(draft, &env), expected);
    }
}

#[test]
fn name_and_kind_rules_fail_with_the_field_path() {
    let cases: Vec<(Mutation, &str)> = vec![
        (
            Box::new(|d| d.agent_profiles[0].name = "Bad Name".into()),
            "agent_profiles[0].name: invalid name \"Bad Name\": a name must start with a lowercase letter",
        ),
        (
            Box::new(|d| d.agent_profiles[2].name = "fast".into()),
            "agent_profiles[2].name: duplicate agent profile name 'fast'",
        ),
        (
            Box::new(|d| d.runtimes.push(d.runtimes[0].clone())),
            "runtimes[1].name: duplicate runtime name 'local'",
        ),
        (
            Box::new(|d| d.projects.push(d.projects[0].clone())),
            "projects[1].name: duplicate project name 'fogon'",
        ),
        (
            Box::new(|d| d.providers = vec!["claude-code".into(), "claude-code".into()]),
            "providers[1]: duplicate provider 'claude-code'",
        ),
        (
            Box::new(|d| d.providers.push("gpt".into())),
            "providers[1]: unknown provider \"gpt\" (known: claude-code, codex, gemini)",
        ),
        (
            Box::new(|d| d.agent_profiles[0].provider = "gpt".into()),
            "agent_profiles[0].provider: unknown provider \"gpt\" (known: claude-code, codex, gemini)",
        ),
        (
            Box::new(|d| d.runtimes[0].kind = Some("docker".into())),
            "runtimes[0].type: unknown runtime type \"docker\" (only 'host' is supported)",
        ),
        (
            Box::new(|d| d.orchestrator.kind = "jira".into()),
            "orchestrator.type: unknown orchestrator type \"jira\" (only 'multica' is supported)",
        ),
    ];
    check_cases(cases);
}

#[test]
fn project_and_setting_rules_fail_with_the_field_path() {
    let cases: Vec<(Mutation, &str)> = vec![
        (
            Box::new(|d| d.projects[0].repos.clear()),
            "projects[0].repos: at least one repo is required",
        ),
        (
            Box::new(|d| d.projects[0].repos[0].home = None),
            "projects[0].repos: exactly one repo must have `home: true`, found 0",
        ),
        (
            Box::new(|d| d.projects[0].repos[1].home = Some(true)),
            "projects[0].repos: exactly one repo must have `home: true`, found 2",
        ),
        (
            Box::new(|d| d.projects[0].repos[1].url = d.projects[0].repos[0].url.clone()),
            "projects[0].repos[1].url: duplicate repo url \"https://github.com/fogondev/fogon\"",
        ),
        (
            Box::new(|d| d.projects[0].repos[1].url = "  ".into()),
            "projects[0].repos[1].url: must not be empty",
        ),
        (
            Box::new(|d| {
                d.human = Some(HumanDraft {
                    language: Some("Spanish".into()),
                });
            }),
            "human.language: \"Spanish\" is not a language tag such as 'es' or 'es-AR'",
        ),
    ];
    check_cases(cases);
}

#[test]
fn every_problem_is_reported_in_file_order() {
    let mut draft = valid();
    draft.orchestrator.kind = "jira".into();
    draft.agent_profiles[0].provider = "gpt".into();
    draft.agent_profiles[2].runtime = "remote".into();
    draft.projects[0].repos[0].home = None;
    draft.human = Some(HumanDraft {
        language: Some("??".into()),
    });
    let env = FakeEnv::with(&[("MULTICA_URL", "https://x.example")]);
    let found = issues(draft, &env);
    let paths: Vec<&str> = found
        .iter()
        .map(|line| line.split(':').next().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "orchestrator.type",
            "orchestrator.token",
            "orchestrator.workspace",
            "agent_profiles[0].provider",
            "agent_profiles[2].runtime",
            "projects[0].repos",
            "human.language",
        ]
    );
}

#[test]
fn unset_or_empty_variables_are_all_named() {
    let env = FakeEnv::with(&[("MULTICA_URL", "  ")]);
    let found = issues(valid(), &env);
    assert_eq!(
        found,
        [
            "orchestrator.url: environment variable MULTICA_URL is not set",
            "orchestrator.token: environment variable MULTICA_API_TOKEN is not set",
            "orchestrator.workspace: environment variable MULTICA_WORKSPACE is not set",
        ]
    );
}

#[test]
fn variables_can_be_part_of_a_url_and_a_double_dollar_is_literal() {
    let mut draft = valid();
    draft.orchestrator.url = "https://${MULTICA_HOST}/multica".into();
    draft.orchestrator.workspace = "$${MULTICA_X}".into();
    let env = FakeEnv::with(&[
        ("MULTICA_HOST", "multica.example.com"),
        ("MULTICA_API_TOKEN", TOKEN),
    ]);
    let factory = load(draft, &env).unwrap();
    assert_eq!(
        factory.orchestrator().url(),
        "https://multica.example.com/multica"
    );
    assert_eq!(factory.orchestrator().workspace(), "${MULTICA_X}");
}

#[test]
fn a_literal_token_is_rejected_and_never_echoed() {
    for literal in [
        TOKEN,
        "prefix-${MULTICA_API_TOKEN}",
        "${MULTICA_API_TOKEN}-suffix",
        "",
        "$${MULTICA_API_TOKEN}",
    ] {
        let mut draft = valid();
        draft.orchestrator.token = Some(literal.into());
        let issue = only_issue(draft, &FakeEnv::standard());
        assert!(
            issue.starts_with(
                "orchestrator.token: must be exactly one environment variable reference"
            ),
            "{issue}"
        );
    }
}

#[test]
fn a_file_without_a_token_uses_the_keychain_and_reads_no_variable() {
    let mut draft = valid();
    draft.orchestrator.token = None;
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    assert_eq!(
        factory.orchestrator().token(),
        &TokenSource::CredentialStore
    );
}

#[test]
fn references_outside_the_orchestrator_fields_are_rejected() {
    let env = FakeEnv::standard();
    let cases: Vec<(Mutation, &str)> = vec![
        (
            Box::new(|d| d.projects[0].repos[0].url = "https://${MULTICA_API_TOKEN}@x".into()),
            "projects[0].repos[0].url",
        ),
        (
            Box::new(|d| d.providers[0] = "${FOGON_X}".into()),
            "providers[0]",
        ),
        (
            Box::new(|d| {
                d.human = Some(HumanDraft {
                    language: Some("${FOGON_X}".into()),
                });
            }),
            "human.language",
        ),
    ];
    for (mutate, path) in cases {
        let mut draft = valid();
        mutate(&mut draft);
        let found = issues(draft, &env);
        assert!(
            found.iter().any(|line| line.starts_with(&format!(
                "{path}: environment variable references are only allowed"
            ))),
            "{path}: {found:?}"
        );
    }
}

#[test]
fn malformed_references_name_the_field() {
    for bad in ["${", "${MULTICA_A", "${}", "${lower}"] {
        let mut draft = valid();
        draft.orchestrator.url = bad.into();
        let issue = only_issue(draft, &FakeEnv::standard());
        assert!(
            issue.starts_with("orchestrator.url: malformed environment variable reference"),
            "{issue}"
        );
    }
}

#[test]
fn an_empty_resolved_value_is_rejected() {
    let mut draft = valid();
    draft.orchestrator.workspace = String::new();
    assert_eq!(
        only_issue(draft, &FakeEnv::standard()),
        "orchestrator.workspace: must not be empty"
    );
}

#[test]
fn variables_outside_the_namespace_are_never_read() {
    let env = FakeEnv::with(&[
        ("GITHUB_TOKEN", "ghp_secret"),
        ("CLAUDE_CODE_OAUTH_TOKEN", "oauth_secret"),
        ("HOME", "/home/x"),
        ("MULTICA_URL", "https://multica.example.com"),
    ]);
    let mut draft = valid();
    draft.orchestrator.token = Some("${GITHUB_TOKEN}".into());
    draft.orchestrator.workspace = "${CLAUDE_CODE_OAUTH_TOKEN}".into();
    draft.orchestrator.url = "https://${HOME}/${MULTICA_URL}".into();
    let found = issues(draft, &env);
    assert_eq!(
        found,
        [
            "orchestrator.url: variable HOME is outside the allowed namespace (MULTICA_*, FOGON_*)",
            "orchestrator.token: variable GITHUB_TOKEN is outside the allowed namespace (MULTICA_*, FOGON_*)",
            "orchestrator.workspace: variable CLAUDE_CODE_OAUTH_TOKEN is outside the allowed namespace (MULTICA_*, FOGON_*)",
        ]
    );
    let asked = env.asked.borrow();
    for forbidden in ["GITHUB_TOKEN", "CLAUDE_CODE_OAUTH_TOKEN", "HOME"] {
        assert!(
            !asked.iter().any(|name| name == forbidden),
            "{forbidden} was read"
        );
    }
}

#[test]
fn file_text_in_messages_is_escaped_and_truncated() {
    let mut draft = valid();
    draft.agent_profiles[0].name = "evil\u{1b}[31m\nname".into();
    draft.agent_profiles[1].provider = "r".repeat(200);
    draft.projects[0].agent_profile = Some("small".into());
    let found = issues(draft, &FakeEnv::standard());
    assert_eq!(found.len(), 2);
    for line in &found {
        assert!(!line.contains(['\u{1b}', '\n']), "{line:?}");
    }
    assert!(found[0].contains("\\u{1b}"), "{}", found[0]);
    assert!(
        found[1].contains(&format!("{}…", "r".repeat(64))),
        "{}",
        found[1]
    );
    assert!(!found[1].contains(&"r".repeat(65)), "{}", found[1]);
}

#[test]
fn the_token_never_appears_in_any_debug_or_display() {
    let factory = load(valid(), &FakeEnv::standard()).unwrap();
    let text = format!(
        "{factory:?}{:?}{:?}",
        factory.orchestrator(),
        factory.orchestrator().token()
    );
    assert!(!text.contains(TOKEN), "{text}");
    assert!(text.contains("Secret(***)"));
}

#[test]
fn the_sync_keys_load_and_are_checked() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.memory_repo = Some("https://github.com/fogondev/project-memory".into());
    draft.runtimes[0].machine = Some("fogon-mac-mini.local_1".into());
    let factory = load(draft, &env).unwrap();
    assert_eq!(
        factory.memory_repo(),
        Some("https://github.com/fogondev/project-memory")
    );
    assert_eq!(
        factory.runtimes()[0].machine.as_deref(),
        Some("fogon-mac-mini.local_1")
    );

    let cases: Vec<(Mutation, &str)> = vec![
        (
            Box::new(|d| d.memory_repo = Some("http://github.com/a/b".into())),
            "memory.repo: invalid repository URL: only https:// URLs are allowed",
        ),
        (
            Box::new(|d| d.runtimes[0].machine = Some(String::new())),
            "runtimes[0].machine: must have 1 to 63 characters: ASCII letters, digits, '.', '-' and '_'",
        ),
        (
            Box::new(|d| d.runtimes[0].machine = Some("a".repeat(64))),
            "runtimes[0].machine: must have 1 to 63 characters: ASCII letters, digits, '.', '-' and '_'",
        ),
        (
            Box::new(|d| d.runtimes[0].machine = Some("bad host".into())),
            "runtimes[0].machine: must have 1 to 63 characters: ASCII letters, digits, '.', '-' and '_'",
        ),
    ];
    for (mutate, expected) in cases {
        let mut draft = valid();
        mutate(&mut draft);
        assert_eq!(only_issue(draft, &env), expected);
    }
}

#[test]
fn repo_urls_follow_the_strict_rules() {
    let env = FakeEnv::standard();
    for bad in [
        "http://github.com/a/b",
        "ssh://git@github.com/a/b",
        "file:///etc/passwd",
        "ext::sh -c id",
        "https://user:secret@github.com/a/b",
        "-https://github.com/a/b",
        "https://github.com/a b",
        "https://github.com/a?x=1",
    ] {
        for memory in [false, true] {
            let mut draft = valid();
            if memory {
                draft.memory_repo = Some(bad.into());
            } else {
                draft.projects[0].repos[1].url = bad.into();
            }
            let issue = only_issue(draft, &env);
            assert!(issue.contains("invalid repository URL"), "{bad}: {issue}");
            assert!(!issue.contains("secret"), "{issue}");
        }
    }
}

#[test]
fn issues_display_as_path_and_message() {
    let issue = ConfigIssue {
        path: "a.b".into(),
        message: "bad".into(),
    };
    assert_eq!(issue.to_string(), "a.b: bad");
    let error = LoadFactoryError::Invalid(vec![issue.clone(), issue]);
    assert_eq!(error.to_string(), "a.b: bad\na.b: bad");
}

#[test]
fn stack_commands_load_validated_and_deduplicated() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.stack_commands = Some(vec!["cargo".into(), "make".into(), "cargo".into()]);
    let factory = load(draft, &env).unwrap();
    assert_eq!(factory.stack_commands().names(), ["cargo", "make"]);
    let without = load(valid(), &env).unwrap();
    assert_eq!(without.stack_commands().names(), &[] as &[String]);
}

#[test]
fn a_bad_stack_command_fails_with_its_position() {
    let env = FakeEnv::standard();
    for (entry, expected) in [
        (
            "sudo",
            "stack_commands[1]: \"sudo\" may never be granted to an agent",
        ),
        (
            "No De",
            "stack_commands[1]: \"No De\" is not a valid command name",
        ),
        ("a,b", "stack_commands[1]: \"a,b\" is not one command name"),
    ] {
        let mut draft = valid();
        draft.stack_commands = Some(vec!["cargo".into(), entry.into()]);
        assert_eq!(only_issue(draft, &env), expected);
    }
}

#[test]
fn install_inputs_take_everything_from_the_factory_and_the_flag_wins_for_the_stack() {
    use crate::factory::application::{MachinePaths, install_inputs};
    use crate::factory::domain::StackCommands;
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.attribution = Some(false);
    draft.stack_commands = Some(vec!["cargo".into(), "make".into()]);
    let factory = load(draft, &env).unwrap();
    let options = install_inputs(&factory, MachinePaths::placeholders(), None).unwrap();
    assert!(!options.attribution);
    assert_eq!(options.stack_commands.names(), ["cargo", "make"]);
    assert_eq!(
        options.orchestrator_host.as_deref(),
        Some("multica.example.com")
    );
    assert_eq!(
        options.project_agents[0].repos,
        ["https://github.com/fogondev/fogon"]
    );
    let mcp = options.mcp.unwrap();
    // One project agent per project (D105): its station is the project's name.
    assert_eq!(mcp.project_of("fogon"), Some("fogon"));

    let flag = Some(StackCommands::new(vec!["node".into()]));
    let options = install_inputs(&factory, MachinePaths::placeholders(), flag).unwrap();
    assert_eq!(options.stack_commands.names(), ["node"]);
}

#[test]
fn install_inputs_make_one_station_per_project() {
    use crate::factory::application::{MachinePaths, install_inputs};
    let env = FakeEnv::standard();
    let mut two = valid();
    let mut second = two.projects[0].clone();
    second.name = "other".into();
    two.projects.push(second);
    let options = install_inputs(
        &load(two, &env).unwrap(),
        MachinePaths::placeholders(),
        None,
    )
    .unwrap();
    let stations: Vec<&str> = options
        .project_agents
        .iter()
        .map(|a| a.station.as_str())
        .collect();
    assert_eq!(stations, ["fogon", "other"]);
    let mcp = options.mcp.unwrap();
    assert_eq!(mcp.project_of("other"), Some("other"));

    let mut none = valid();
    none.projects.clear();
    let options = install_inputs(
        &load(none, &env).unwrap(),
        MachinePaths::placeholders(),
        None,
    )
    .unwrap();
    assert_eq!(options.project_agents, []);
}

fn with_limits(tokens: Option<i64>, minutes: Option<i64>, pace: Option<&str>) -> FactoryDraft {
    let mut draft = valid();
    draft.agent_profiles[0].limits = Some(LimitsDraft { tokens, minutes });
    draft.agent_profiles[0].pace = pace.map(str::to_owned);
    draft
}

#[test]
fn a_profile_without_limits_has_none_and_the_pace_that_uses_the_budget() {
    let factory = load(valid(), &FakeEnv::standard()).unwrap();
    let profile = &factory.agent_profiles()[0];
    assert_eq!(profile.limits, None);
    assert_eq!(profile.pace, crate::factory::domain::Pace::UseBudget);
}

#[test]
fn limits_and_pace_are_read_from_the_profile() {
    let draft = with_limits(Some(400_000), Some(60), Some("finish_fast"));
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    let profile = &factory.agent_profiles()[0];
    let limits = profile.limits.unwrap();
    assert_eq!((limits.tokens, limits.minutes), (Some(400_000), Some(60)));
    assert_eq!(profile.pace, crate::factory::domain::Pace::FinishFast);
    let only_time = load(with_limits(None, Some(30), None), &FakeEnv::standard()).unwrap();
    let limits = only_time.agent_profiles()[0].limits.unwrap();
    assert_eq!((limits.tokens, limits.minutes), (None, Some(30)));
}

#[test]
fn an_undersized_budget_is_refused_and_the_error_says_why() {
    let env = FakeEnv::standard();
    let tokens = only_issue(with_limits(Some(5_000), None, None), &env);
    assert!(
        tokens.starts_with("agent_profiles[0].limits.tokens: "),
        "{tokens}"
    );
    assert!(tokens.contains("at least 100000"), "{tokens}");
    assert!(tokens.contains("stop early"), "{tokens}");
    let minutes = only_issue(with_limits(None, Some(2), None), &env);
    assert!(
        minutes.starts_with("agent_profiles[0].limits.minutes: "),
        "{minutes}"
    );
    assert!(minutes.contains("at least 5"), "{minutes}");
}

#[test]
fn absurd_or_empty_limits_and_an_unknown_pace_are_refused() {
    let env = FakeEnv::standard();
    for (draft, path) in [
        (with_limits(Some(-1), None, None), "limits.tokens"),
        (
            with_limits(Some(2_000_000_000), None, None),
            "limits.tokens",
        ),
        (with_limits(None, Some(100_000), None), "limits.minutes"),
        (with_limits(None, None, None), "limits"),
        (with_limits(Some(400_000), None, Some("fast")), "pace"),
    ] {
        let found = only_issue(draft, &env);
        assert!(
            found.starts_with(&format!("agent_profiles[0].{path}: ")),
            "{found}"
        );
    }
}

#[test]
fn the_installed_agent_carries_its_profile_limits() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.agent_profiles[1].limits = Some(LimitsDraft {
        tokens: Some(400_000),
        minutes: Some(60),
    });
    let factory = load(draft, &env).unwrap();
    let options = install_inputs(&factory, MachinePaths::placeholders(), None).unwrap();
    let limits = options.project_agents[0].limits.unwrap();
    assert_eq!((limits.tokens, limits.minutes), (Some(400_000), Some(60)));
}

#[test]
fn an_omitted_harness_follows_the_default_rule_and_an_explicit_one_always_wins() {
    let mut draft = valid();
    draft.agent_profiles[0].model = Some("qwen3-coder:30b".into());
    draft.agent_profiles[1].model = Some("opus".into());
    draft.agent_profiles[2].model = Some("qwen3-coder:30b".into());
    draft.agent_profiles[2].harness = Some("lean".into());
    let mut explicit = profile("tuned");
    explicit.model = Some("opus".into());
    explicit.harness = Some("guided".into());
    draft.agent_profiles.push(explicit);
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    let harness: Vec<_> = factory
        .agent_profiles()
        .iter()
        .map(|p| p.harness.id())
        .collect();
    assert_eq!(harness, ["guided", "lean", "lean", "guided"]);
}
