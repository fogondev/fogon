//! `load_factory` through its ports, with fakes.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::cell::RefCell;
use std::collections::HashMap;

use crate::shared::domain::Secret;

use super::*;
use crate::factory::domain::{
    AgentDraft, Billing, Factory, FactoryDraft, HumanDraft, IntegrationGate, Level,
    OrchestratorDraft, OrchestratorKind, PriceDraft, ProjectDraft, Provider, RepoDraft, Role,
    RuntimeDraft, RuntimeKind, TokenSource,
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

fn agent(name: &str, role: &str) -> AgentDraft {
    AgentDraft {
        name: name.into(),
        role: role.into(),
        provider: "claude-code".into(),
        runtime: "local".into(),
        ..AgentDraft::default()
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
        agents: vec![
            agent("architect", "architect"),
            agent("dev", "developer"),
            agent("gate", "ci-gate"),
        ],
        agent_profiles: Vec::new(),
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
            agent_profile: None,
            done_criteria: Vec::new(),
            team: vec!["architect".into(), "dev".into(), "gate".into()],
            integration_gate: None,
            base_branch: None,
        }],
        human: Some(HumanDraft {
            language: Some("es-AR".into()),
        }),
        memory_repo: None,
        attribution: None,
        stack_commands: None,
        telemetry: None,
        routing: None,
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
    let agents = factory.agents();
    assert_eq!(agents.len(), 3);
    assert_eq!(agents[1].role, Role::Developer);
    assert_eq!(agents[1].runtime.as_str(), "local");
    assert_eq!(
        (
            agents[0].autonomy,
            agents[0].verbosity,
            agents[0].strictness
        ),
        (Level::Medium, Level::Medium, Level::Medium)
    );
    let project = &factory.projects()[0];
    assert_eq!(project.name.as_str(), "fogon");
    assert!(project.repos[0].home && !project.repos[1].home);
    assert_eq!(project.team.len(), 3);
    assert_eq!(project.integration_gate, IntegrationGate::Ci);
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
    draft.agents.clear();
    draft.projects.clear();
    draft.human = None;
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    assert!(factory.agents().is_empty() && factory.projects().is_empty());
    assert_eq!(factory.human().language.as_str(), "en");

    let mut draft = valid();
    draft.runtimes[0].kind = None;
    draft.agents[0].personality = Some("calm".into());
    draft.agents[0].autonomy = Some("high".into());
    draft.agents[0].verbosity = Some("low".into());
    draft.agents[0].strictness = Some("medium".into());
    draft.human = Some(HumanDraft { language: None });
    let factory = load(draft, &FakeEnv::standard()).unwrap();
    assert_eq!(factory.runtimes()[0].kind, RuntimeKind::Host);
    let first = &factory.agents()[0];
    assert_eq!(first.personality.as_deref(), Some("calm"));
    assert_eq!((first.autonomy, first.verbosity), (Level::High, Level::Low));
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
    draft.agents[1].runtime = "remote".into();
    assert_eq!(
        only_issue(draft, &env),
        "agents[1].runtime: unknown runtime \"remote\" (declared runtimes: local)"
    );

    let mut draft = valid();
    draft.providers = vec!["codex".into()];
    draft.agents.truncate(1);
    draft.projects[0].team.truncate(1);
    assert_eq!(
        only_issue(draft, &env),
        "agents[0].provider: provider 'claude-code' is not listed in providers"
    );
}

#[test]
fn a_broken_reference_to_a_provider_or_team_member_is_reported_once() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.providers = vec!["codex".into()];
    let found = issues(draft, &env);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(
        found
            .iter()
            .all(|line| line.contains("not listed in providers"))
    );

    let mut draft = valid();
    draft.projects[0].team.push("ghost".into());
    assert_eq!(
        only_issue(draft, &env),
        "projects[0].team[3]: unknown agent \"ghost\""
    );
}

/// AC28: `integration_gate` defaults to `ci`, accepts `devops`, refuses anything else, and the
/// team must have the agent of the gate it chooses.
#[test]
fn the_integration_gate_is_checked_against_the_team() {
    let env = FakeEnv::standard();
    let factory = load(valid(), &env).unwrap();
    assert_eq!(factory.projects()[0].integration_gate, IntegrationGate::Ci);

    let mut draft = valid();
    draft.projects[0].integration_gate = Some("devops".into());
    assert_eq!(
        only_issue(draft.clone(), &env),
        "projects[0].team: integration_gate devops needs an agent with role devops on the team"
    );
    draft.agents.push(agent("ops", "devops"));
    draft.projects[0].team.push("ops".into());
    let factory = load(draft, &env).unwrap();
    assert_eq!(
        factory.projects()[0].integration_gate,
        IntegrationGate::DevOps
    );

    let mut draft = valid();
    draft.projects[0].integration_gate = Some("none".into());
    assert_eq!(
        only_issue(draft, &env),
        "projects[0].integration_gate: \"none\" is not one of: ci, devops"
    );

    let mut draft = valid();
    draft.agents.pop();
    draft.projects[0].team.pop();
    assert_eq!(
        only_issue(draft, &env),
        "projects[0].team: integration_gate ci needs an agent with role ci-gate on the team"
    );
}

/// The hook of the `ci-gate` role is a Claude Code hook: another provider is refused.
#[test]
fn a_ci_gate_agent_must_use_claude_code() {
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.providers.push("codex".into());
    draft.agents[2].provider = "codex".into();
    assert_eq!(
        only_issue(draft, &env),
        "agents[2].provider: the ci-gate role needs the claude-code provider (its hook is a Claude Code hook)"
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
            Box::new(|d| {
                d.agents[0].name = "Bad Name".into();
                d.projects[0].team.remove(0);
            }),
            "agents[0].name: invalid name \"Bad Name\": a name must start with a lowercase letter",
        ),
        (
            Box::new(|d| {
                d.agents[1].name = "architect".into();
                d.projects[0].team.truncate(1);
            }),
            "agents[1].name: duplicate agent name 'architect' (also agents[0])",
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
            Box::new(|d| d.agents[0].role = "wizard".into()),
            "agents[0].role: unknown role \"wizard\" (known: chief-of-staff, architect, developer, devops, ciso, qa, ci-gate)",
        ),
        (
            Box::new(|d| d.agents[0].provider = "gpt".into()),
            "agents[0].provider: unknown provider \"gpt\" (known: claude-code, codex, gemini)",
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
            Box::new(|d| d.projects[0].team.push("dev".into())),
            "projects[0].team[3]: duplicate team member 'dev'",
        ),
        (
            Box::new(|d| d.agents[0].autonomy = Some("extreme".into())),
            "agents[0].autonomy: \"extreme\" is not one of low, medium, high",
        ),
        (
            Box::new(|d| d.agents[0].strictness = Some("x".into())),
            "agents[0].strictness: \"x\" is not one of low, medium, high",
        ),
        (
            Box::new(|d| {
                d.human = Some(HumanDraft {
                    language: Some("Spanish".into()),
                });
            }),
            "human.language: \"Spanish\" is not a language tag such as 'es' or 'es-AR'",
        ),
        (
            Box::new(|d| d.agents[0].personality = Some("x".repeat(1001))),
            "agents[0].personality: at most 1000 characters, got 1001",
        ),
    ];
    check_cases(cases);
}

#[test]
fn a_personality_of_exactly_1000_characters_is_accepted() {
    let mut draft = valid();
    draft.agents[0].personality = Some("x".repeat(1000));
    assert!(load(draft, &FakeEnv::standard()).is_ok());
}

#[test]
fn every_problem_is_reported_in_file_order() {
    let mut draft = valid();
    draft.orchestrator.kind = "jira".into();
    draft.agents[0].role = "wizard".into();
    draft.agents[1].runtime = "remote".into();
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
            "agents[0].role",
            "agents[1].runtime",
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
            Box::new(|d| d.agents[0].name = "${MULTICA_X}".into()),
            "agents[0].name",
        ),
        (
            Box::new(|d| d.agents[0].personality = Some("${MULTICA_API_TOKEN}".into())),
            "agents[0].personality",
        ),
        (
            Box::new(|d| d.projects[0].repos[0].url = "https://${MULTICA_API_TOKEN}@x".into()),
            "projects[0].repos[0].url",
        ),
        (
            Box::new(|d| d.projects[0].team[0] = "${FOGON_X}".into()),
            "projects[0].team[0]",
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
    draft.agents[0].name = "evil\u{1b}[31m\nname".into();
    draft.agents[1].role = "r".repeat(200);
    draft.projects[0].team.clear();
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
    draft.memory_repo = Some("https://github.com/fogondev/brigade-memory".into());
    draft.runtimes[0].machine = Some("fogon-mac-mini.local_1".into());
    draft.agents[0].display_name = Some("  Chief of Staff  ".into());
    let factory = load(draft, &env).unwrap();
    assert_eq!(
        factory.memory_repo(),
        Some("https://github.com/fogondev/brigade-memory")
    );
    assert_eq!(
        factory.runtimes()[0].machine.as_deref(),
        Some("fogon-mac-mini.local_1")
    );
    assert_eq!(
        factory.agents()[0].display_name.as_deref(),
        Some("Chief of Staff")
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
        (
            Box::new(|d| d.agents[0].display_name = Some("   ".into())),
            "agents[0].display_name: must have 1 to 64 characters after trimming, without control characters",
        ),
        (
            Box::new(|d| d.agents[0].display_name = Some("a".repeat(65))),
            "agents[0].display_name: must have 1 to 64 characters after trimming, without control characters",
        ),
        (
            Box::new(|d| d.agents[0].display_name = Some("a\u{1b}b".into())),
            "agents[0].display_name: must have 1 to 64 characters after trimming, without control characters",
        ),
        (
            Box::new(|d| d.agents[0].display_name = Some("${MULTICA_URL}".into())),
            "agents[0].display_name: environment variable references are only allowed in orchestrator.url, orchestrator.token and orchestrator.workspace",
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
            "stack_commands[1]: \"sudo\" may never be granted to a role",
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
    assert_eq!(options.repos, ["https://github.com/fogondev/fogon"]);
    let mcp = options.mcp.unwrap();
    // Memory is the project's (harness v2, S2): the install names it, the role does not.
    assert_eq!(mcp.project, "fogon");
    let agents = mcp.agents;
    assert_eq!(agents["architect"], "architect");
    assert_eq!(agents["developer"], "dev");

    let flag = Some(StackCommands::new(vec!["node".into()]));
    let options = install_inputs(&factory, MachinePaths::placeholders(), flag).unwrap();
    assert_eq!(options.stack_commands.names(), ["node"]);
}

#[test]
fn install_inputs_key_memory_by_the_one_project_and_refuse_several() {
    use crate::factory::application::{MachinePaths, install_inputs};
    let env = FakeEnv::standard();
    // A factory with no project has no name to key memory by: it keeps the shared `default`.
    let mut none = valid();
    none.projects.clear();
    let options = install_inputs(
        &load(none, &env).unwrap(),
        MachinePaths::placeholders(),
        None,
    )
    .unwrap();
    assert_eq!(options.mcp.unwrap().project, "default");

    let mut two = valid();
    let mut second = two.projects[0].clone();
    second.name = "other".into();
    two.projects.push(second);
    let error = install_inputs(
        &load(two, &env).unwrap(),
        MachinePaths::placeholders(),
        None,
    )
    .unwrap_err();
    let text = error.to_string();
    assert!(
        text.contains("exactly one project") && text.contains("fogon, other"),
        "{text}"
    );
}

#[test]
fn install_inputs_refuse_a_role_with_two_agents_with_the_message_install_prints() {
    use crate::factory::application::{MachinePaths, install_inputs};
    let env = FakeEnv::standard();
    let mut draft = valid();
    draft.agents.push(agent("dev2", "developer"));
    draft.projects[0].team.push("dev2".into());
    let factory = load(draft, &env).unwrap();
    let error = install_inputs(&factory, MachinePaths::placeholders(), None).unwrap_err();
    assert_eq!(
        error.to_string(),
        "role developer has 2 agents (dev, dev2): the memory server needs exactly one per role"
    );
}
