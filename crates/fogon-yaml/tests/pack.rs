//! Contract tests of the embedded brigade pack (AC2).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use fogon_core::factory::application::{BrigadePack, desired_workflow, placeholders};
use fogon_core::factory::application::{
    Environment, FactorySource, FactorySourceError, load_factory,
};
use fogon_core::factory::domain::{FactoryDraft, IntegrationGate, Role};
use fogon_yaml::EmbeddedBrigadePack;

const ROLES: [Role; 7] = Role::ALL;

#[test]
fn every_role_has_a_document_with_its_id_and_a_description() {
    for role in ROLES {
        let doc = EmbeddedBrigadePack.role(role).unwrap();
        assert!(!doc.description.trim().is_empty(), "{}", role.id());
        assert!(
            doc.instructions
                .starts_with(&format!("---\nid: {}\n", role.id())),
            "{}",
            role.id()
        );
        assert!(doc.instructions.contains("# Instructions"), "{}", role.id());
    }
    assert_eq!(
        EmbeddedBrigadePack
            .role(Role::Architect)
            .unwrap()
            .description,
        "Turns a feature issue into a spec, an ADR when a decision is needed, and an API contract before any code is written"
    );
}

/// AC39/AC40: QA automation writes test directories only (a first fence, the CISO checks the diff),
/// never DevOps-owned files, runs only `fogon qa run` among the `fogon` commands, has no network.
#[test]
fn the_qa_role_has_the_permissions_of_the_spec() {
    let doc = EmbeddedBrigadePack.role(Role::Qa).unwrap();
    let permissions = doc.permissions;
    assert_eq!(
        permissions.write,
        [
            "tests/**",
            "**/*_tests.rs",
            "qa/**",
            ".fogon/reviews/**",
            ".fogon/tmp/**"
        ]
    );
    assert_eq!(
        permissions.commands,
        ["multica", "git", "gh", "fogon qa run"]
    );
    assert!(permissions.stack_commands);
    assert!(!permissions.network);
    for denied in ["Makefile", ".github/**", "scripts/**", ".cargo/**"] {
        assert!(
            permissions.deny_write.iter().any(|d| d == denied),
            "{denied}"
        );
    }
    assert!(!permissions.write.iter().any(|w| w.starts_with("crates")));
    assert_eq!(
        doc.description,
        "QA automation: writes and keeps the automated behavior and E2E tests CI runs; a specialist invoked by test-suite tasks"
    );
    let text = doc.instructions;
    assert!(text.contains("test modules and test directories only"));
    assert!(!text.contains("fogon_rejects_qa") && !text.contains("gate: qa"));
}

/// Only the QA policy carries the `fogon qa run` entry, and the only other `fogon` entry a role
/// lists is `fogon handoff` (E-001, D87).
#[test]
fn only_the_qa_role_may_run_the_qa_runner() {
    for role in Role::ALL {
        let commands = EmbeddedBrigadePack.role(role).unwrap().permissions.commands;
        assert_eq!(
            commands.iter().any(|c| c == "fogon qa run"),
            role == Role::Qa,
            "{}",
            role.id()
        );
        for command in commands.iter().filter(|c| c.starts_with("fogon")) {
            assert!(
                command == "fogon qa run" || command == "fogon handoff",
                "{}: {command}",
                role.id()
            );
        }
    }
}

/// AC31: the roles' texts after the migration (D76, D77): the integration gate hands to the CISO,
/// QA is no longer a gate, and the criteria mapping replaces QA's report.
#[test]
fn the_handoff_transitions_skip_qa() {
    let text = |role: Role| EmbeddedBrigadePack.role(role).unwrap().instructions;
    let front = |role: Role| {
        let text = text(role);
        let end = text.find("\n---\n").unwrap();
        text[..end].to_owned()
    };
    assert!(front(Role::Qa).contains("done: { test_suite: integration }"));
    assert!(front(Role::Qa).contains("receives: [test_suite]"));
    assert!(front(Role::DevOps).contains("approve: { integration: security_review }"));
    assert!(front(Role::CiGate).contains("approve: { integration: security_review }"));
    assert!(front(Role::Ciso).contains("security_review: ready_for_human"));

    // The Developer's handoff carries the head, the pull request and the criteria (through
    // `fogon handoff`, D87).
    let developer = text(Role::Developer);
    for field in ["--to ci-gate", "--head", "--pr", "criteria:", "not_run"] {
        assert!(developer.contains(field), "{field}");
    }
    assert!(developer.contains("the CI gate"));
    assert!(!developer.contains("QA (`qa`)"));

    // The CISO reads the integration verdict's table and no QA report, and checks each mapped test.
    let ciso = text(Role::Ciso);
    assert!(ciso.contains("criteria table"));
    assert!(!ciso.contains("Read the QA report"));
    assert!(!ciso.contains("<issue-key>-qa.md`, and"));
    assert!(ciso.contains("each mapped test exists"));
    assert!(ciso.contains("`/proc`") && ciso.contains("nextest-shaped"));

    // The Pass names the gate's author and the table, resets the counter on resume (F3) and
    // checks that infrastructure children were merged (N4).
    let chief = text(Role::ChiefOfStaff);
    assert!(chief.contains("authored by the `ci-gate` agent"));
    assert!(chief.contains("criteria table") && chief.contains("`NOT RUN`"));
    assert!(chief.contains("write 0 to `fogon_rejects_integration`"));
    assert!(chief.contains("every infrastructure child's pull request was merged"));
    assert!(!chief.contains("fogon_rejects_qa"));
}

/// AC31 and AC41: no role text or template step names `qa` as a status or says QA approves; the
/// only mentions left are the QA automation role and `fogon qa run`.
#[test]
fn nothing_says_qa_is_a_status_or_approves() {
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    assert!(template.steps.iter().all(|step| step.status_key != "qa"));
    for step in &template.steps {
        for phrase in ["to qa", "move the issue to qa", "qa gate", "QA report"] {
            assert!(!step.instructions.contains(phrase), "{phrase}");
        }
    }
    for role in ROLES {
        let text = EmbeddedBrigadePack.role(role).unwrap().instructions;
        for phrase in [
            "QA approves",
            "QA verdict",
            "QA (`qa`)",
            "integration -> qa",
            "fogon_rejects_qa",
            "`qa` gate",
        ] {
            assert!(!text.contains(phrase), "{}: {phrase}", role.id());
        }
    }
}

/// AC30: the `ci-gate` role has no permission at all, and its instructions say what to do when
/// the hook is missing.
#[test]
fn the_ci_gate_role_has_no_permissions_and_a_fixed_reply() {
    let doc = EmbeddedBrigadePack.role(Role::CiGate).unwrap();
    let permissions = doc.permissions;
    assert!(permissions.read.is_empty() && permissions.write.is_empty());
    assert!(permissions.commands.is_empty() && !permissions.stack_commands);
    assert!(!permissions.network);
    assert!(
        doc.instructions
            .contains("reply only `ci-gate hook missing`")
    );
}

/// D76's text carries D66's rule R1 for the `ci-gate` run token (N5).
#[test]
fn the_design_says_the_ci_gate_token_follows_rule_r1_of_d66() {
    let design = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/DESIGN.md"),
    )
    .unwrap();
    let row = |id: &str| {
        design
            .lines()
            .find(|line| line.starts_with(&format!("| {id} |")))
            .unwrap_or_else(|| panic!("{id} is missing from docs/DESIGN.md"))
            .to_owned()
    };
    let d76 = row("D76");
    assert!(
        d76.contains("D66") && d76.contains("R1") && d76.contains("warm pool"),
        "{d76}"
    );
    assert!(d76.contains("ci-gate") && row("D77").contains("QA automation"));
}

/// AC26: infrastructure has its own entry, handled by DevOps, followed by the CISO.
#[test]
fn the_template_has_the_infra_entry() {
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    let step = |key: &str| template.steps.iter().find(|s| s.status_key == key).unwrap();
    assert_eq!(step("infra").handler, Some(Role::DevOps));
    assert_eq!(step("infra").status_name.as_deref(), Some("Infrastructure"));
    assert_eq!(
        step("infra").next_status_key.as_deref(),
        Some("security_review")
    );
    // FOGO-178: the send-back by `fogon_kind` lives in the table, not in the step's text.
    assert_eq!(
        step("security_review").back_by_kind["infrastructure"],
        "infra"
    );
    assert!(!step("security_review").instructions.contains("fogon_kind"));
    assert!(!step("integration").instructions.contains("infrastructure"));
}

/// AC27 and `AC27b`: infrastructure tasks go through `infra`, and the CISO checks every required
/// check on the head of an infrastructure pull request.
#[test]
fn the_roles_route_infrastructure_through_infra() {
    let text = |role: Role| EmbeddedBrigadePack.role(role).unwrap().instructions;
    let (chief, devops, ciso) = (
        text(Role::ChiefOfStaff),
        text(Role::DevOps),
        text(Role::Ciso),
    );
    assert!(chief.contains("3. Move it to `infra`."));
    assert!(devops.contains("receives: [infra, integration]"));
    assert!(devops.contains("`transition: infra -> security_review`"));
    assert!(ciso.contains("gh pr checks <pr> --required"));
    assert!(ciso.contains("Reject it back to `infra`"));
}

#[test]
fn the_instructions_are_the_role_file_verbatim() {
    let on_disk = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../roles/developer/ROLE.md"),
    )
    .unwrap();
    assert_eq!(
        EmbeddedBrigadePack
            .role(Role::Developer)
            .unwrap()
            .instructions,
        on_disk
    );
}

#[test]
fn a_status_key_repeats_only_for_steps_with_different_gates() {
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    for (index, step) in template.steps.iter().enumerate() {
        for other in &template.steps[index + 1..] {
            if other.status_key == step.status_key {
                assert!(step.when_gate.is_some() && other.when_gate.is_some());
                assert_ne!(step.when_gate, other.when_gate);
            }
        }
    }
}

#[test]
fn test_suite_is_handled_by_qa_automation_and_goes_to_integration() {
    // AC39
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    let step = template
        .steps
        .iter()
        .find(|s| s.status_key == "test_suite")
        .unwrap();
    assert_eq!(step.handler, Some(Role::Qa));
    assert_eq!(step.status_name.as_deref(), Some("Test suite"));
    assert_eq!(step.next_status_key.as_deref(), Some("integration"));
}

#[test]
fn the_template_is_well_formed() {
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    assert_eq!(template.name, "Fogón brigade");
    let keys: Vec<&str> = template
        .steps
        .iter()
        .map(|s| s.status_key.as_str())
        .collect();
    assert_eq!(
        keys,
        [
            "backlog",
            "todo",
            "spec_ready",
            "design_review",
            "in_dev",
            "infra",
            "test_suite",
            "integration",
            "integration",
            "security_review",
            "ready_for_human",
            "blocked",
            "done",
            "cancelled"
        ]
    );
    // AC41: both variants of `integration` go to security_review and back to in_dev; no `qa` step.
    let step = |key: &str| template.steps.iter().find(|s| s.status_key == key).unwrap();
    let integration: Vec<_> = template
        .steps
        .iter()
        .filter(|s| s.status_key == "integration")
        .collect();
    assert_eq!(integration.len(), 2);
    assert_eq!(integration[0].when_gate, Some(IntegrationGate::Ci));
    assert_eq!(integration[0].handler, Some(Role::CiGate));
    assert_eq!(integration[1].when_gate, Some(IntegrationGate::DevOps));
    assert_eq!(integration[1].handler, Some(Role::DevOps));
    for variant in &integration {
        assert_eq!(variant.next_status_key.as_deref(), Some("security_review"));
        assert_eq!(variant.back_status_key.as_deref(), Some("in_dev"));
    }
    assert!(integration[0].instructions.contains("ci-gate hook missing"));
    assert!(
        step("security_review")
            .instructions
            .contains("Read the integration verdict and its criteria mapping first")
    );
    // Every next/back key is a step of the template.
    for step in &template.steps {
        for target in [&step.next_status_key, &step.back_status_key]
            .into_iter()
            .flatten()
        {
            assert!(keys.contains(&target.as_str()), "{target}");
        }
    }
    // Every handled step has instructions; a step without a handler has none.
    for step in &template.steps {
        assert_eq!(
            step.handler.is_some(),
            !step.instructions.is_empty(),
            "{}",
            step.status_key
        );
    }
    // Only documented placeholders. `{memory_repo}` is still replaced but no longer used: memory
    // is Brasa's tools now (D62), not a repository to check out.
    let mut used = placeholders(&template.preamble);
    used.sort();
    used.dedup();
    assert_eq!(used, ["human_language", "project", "project_repo"]);
    for step in &template.steps {
        assert!(
            placeholders(&step.instructions).is_empty(),
            "{}",
            step.status_key
        );
    }
}

struct Env;

impl Environment for Env {
    fn var(&self, name: &str) -> Option<String> {
        (name == "MULTICA_API_TOKEN").then(|| "t".to_owned())
    }
}

struct Source(FactoryDraft);

impl FactorySource for Source {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

#[test]
#[allow(clippy::too_many_lines)] // the expected text of the steps is part of the test
fn rendering_for_the_current_brigade_gives_what_render_py_gives() {
    use fogon_core::factory::domain::{
        AgentDraft, HumanDraft, OrchestratorDraft, ProjectDraft, RepoDraft, RuntimeDraft,
    };
    let agent = |name: &str| AgentDraft {
        name: name.into(),
        role: name.into(),
        provider: "claude-code".into(),
        runtime: "local".into(),
        ..AgentDraft::default()
    };
    let draft = FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".into(),
            url: "https://multica.example.com".into(),
            token: Some("${MULTICA_API_TOKEN}".into()),
            workspace: "fogon-dev".into(),
        },
        providers: vec!["claude-code".into()],
        provider_billing: vec![],
        pricing: vec![],
        runtimes: vec![RuntimeDraft {
            name: "local".into(),
            kind: None,
            machine: Some("m1".into()),
        }],
        agents: [
            "chief-of-staff",
            "architect",
            "developer",
            "devops",
            "ciso",
            "qa",
            "ci-gate",
        ]
        .map(agent)
        .to_vec(),
        projects: vec![ProjectDraft {
            name: "fogon".into(),
            repos: vec![RepoDraft {
                url: "https://github.com/fogondev/fogon".into(),
                home: Some(true),
            }],
            team: [
                "chief-of-staff",
                "architect",
                "developer",
                "devops",
                "ciso",
                "qa",
                "ci-gate",
            ]
            .map(String::from)
            .to_vec(),
            integration_gate: None,
            base_branch: None,
        }],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        memory_repo: Some("https://github.com/fogondev/brigade-memory".into()),
        attribution: None,
        stack_commands: None,
        telemetry: None,
        routing: None,
    };
    let factory = load_factory(&Source(draft), &Env).unwrap();
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    let workflow = desired_workflow(
        &template,
        &factory,
        &factory.projects()[0],
        "https://github.com/fogondev/brigade-memory",
    )
    .unwrap();

    assert_eq!(workflow.name, "Fogón brigade (fogon)");
    assert_eq!(
        workflow.description,
        "Gates of the Fogón brigade (D31) for project fogon. Managed by fogon sync: edit factory.yaml, not this workflow."
    );
    let preamble = "Project: fogon. Fogón clones the project repository https://github.com/fogondev/fogon into the run directory before your turn (D70): work in that clone, never with `multica repo checkout`. Your sandbox keeps its `.git/config` and `.git/hooks` read-only, so never set tracking, remotes or config: to work on an existing branch, `git switch --no-track -c fogon/<issue-key> origin/fogon/<issue-key>`; push with `git push origin <branch>`, never `-u`. Read `.fogon/scope.md` of the project repository before anything else: it has the project's stack, rules and definition of done. Write comment files under `.fogon/tmp/` in the run directory. The human reads and writes Spanish: every message addressed to the human has its body in Spanish (D45); everything else stays in English. Follow your role instructions; this step tells you what to do now.";

    let backlog = &workflow.steps[0];
    assert_eq!(
        (
            backlog.status_key.as_str(),
            backlog.handler.as_ref(),
            backlog.instructions.as_str()
        ),
        ("backlog", None, "")
    );
    let todo = &workflow.steps[1];
    assert_eq!(todo.status_key, "todo");
    assert_eq!(
        todo.handler
            .as_ref()
            .map(fogon_core::shared::domain::Name::as_str),
        Some("chief-of-staff")
    );
    assert_eq!(todo.next_status_key.as_deref(), Some("spec_ready"));
    assert_eq!(todo.back_status_key, None);
    assert_eq!(
        todo.instructions,
        format!(
            "{preamble}\n\nNew request. Follow 'A new request (todo)' of your instructions. When the issue stands alone, post the handoff to the Architect and move the issue to spec_ready."
        )
    );
    let in_dev = &workflow.steps[4];
    assert_eq!(in_dev.status_key, "in_dev");
    assert_eq!(
        in_dev
            .handler
            .as_ref()
            .map(fogon_core::shared::domain::Name::as_str),
        Some("developer")
    );
    assert_eq!(in_dev.next_status_key.as_deref(), Some("integration"));
    assert_eq!(
        in_dev.instructions,
        format!(
            "{preamble}\n\nImplement the spec on the branch fogon/<issue-key> against the contract, test first. Before writing code, estimate its size as your instructions say and stop to ask for a split when it is too big. Run every local check, push, open or update the draft pull request, post the handoff (with `head`, `pr` and `criteria`) to the integration gate and move the issue to integration."
        )
    );
    // AC29: a `ci` project's `integration` is the mechanical gate and has no `qa` step.
    let statuses: Vec<&str> = workflow
        .steps
        .iter()
        .map(|s| s.status_key.as_str())
        .collect();
    assert_eq!(
        statuses.iter().filter(|key| **key == "integration").count(),
        1
    );
    assert!(!statuses.contains(&"qa"));
    let integration = workflow
        .steps
        .iter()
        .find(|s| s.status_key == "integration")
        .unwrap();
    assert_eq!(
        integration
            .handler
            .as_ref()
            .map(fogon_core::shared::domain::Name::as_str),
        Some("ci-gate")
    );
    assert_eq!(
        integration.next_status_key.as_deref(),
        Some("security_review")
    );
    let design = &workflow.steps[3];
    assert_eq!(design.back_status_key.as_deref(), Some("spec_ready"));
}

/// AC29: a `devops` project renders `integration` with the DevOps handler (and still no `qa`),
/// and a `ci` project whose team has no `ci-gate` is refused when loaded.
#[test]
fn a_devops_project_renders_the_devops_gate() {
    use fogon_core::factory::domain::{
        AgentDraft, HumanDraft, OrchestratorDraft, ProjectDraft, RepoDraft, RuntimeDraft,
    };
    let roles = [
        "chief-of-staff",
        "architect",
        "developer",
        "devops",
        "ciso",
        "qa",
    ];
    let agent = |name: &str| AgentDraft {
        name: name.into(),
        role: name.into(),
        provider: "claude-code".into(),
        runtime: "local".into(),
        ..AgentDraft::default()
    };
    let draft = |gate: &str| FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".into(),
            url: "https://multica.example.com".into(),
            token: Some("${MULTICA_API_TOKEN}".into()),
            workspace: "fogon-dev".into(),
        },
        providers: vec!["claude-code".into()],
        runtimes: vec![RuntimeDraft {
            name: "local".into(),
            kind: None,
            machine: Some("m1".into()),
        }],
        agents: roles.map(agent).to_vec(),
        projects: vec![ProjectDraft {
            name: "site".into(),
            repos: vec![RepoDraft {
                url: "https://github.com/fogondev/site".into(),
                home: Some(true),
            }],
            team: roles.map(String::from).to_vec(),
            integration_gate: Some(gate.into()),
            base_branch: None,
        }],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        ..FactoryDraft::default()
    };
    let factory = load_factory(&Source(draft("devops")), &Env).unwrap();
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    let workflow = desired_workflow(&template, &factory, &factory.projects()[0], "m").unwrap();
    let integration: Vec<_> = workflow
        .steps
        .iter()
        .filter(|s| s.status_key == "integration")
        .collect();
    assert_eq!(integration.len(), 1);
    assert_eq!(
        integration[0]
            .handler
            .as_ref()
            .map(fogon_core::shared::domain::Name::as_str),
        Some("devops")
    );
    assert!(
        integration[0]
            .instructions
            .contains("criteria mapping check")
    );
    assert!(workflow.steps.iter().all(|s| s.status_key != "qa"));
    // Without a ci-gate agent, the default gate is refused when the file is loaded.
    let error = load_factory(&Source(draft("ci")), &Env)
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("integration_gate ci needs an agent with role ci-gate"),
        "{error}"
    );
}

/// AC15 (FOGO-178): the `workflow` block is rendered from the sync state, with `back_by_kind` from
/// the template and the `integration` variant of each project's gate.
#[test]
#[allow(clippy::too_many_lines)] // the factory and its state are part of the test
fn the_workflow_block_is_rendered_from_the_sync_state() {
    use std::str::FromStr;

    use fogon_core::factory::application::workflow_policy;
    use fogon_core::factory::domain::{
        AgentDraft, AgentState, FogonId, HumanDraft, OrchestratorDraft, ProjectDraft, ProjectState,
        Provider, RemoteId, RepoDraft, RuntimeDraft,
    };
    use fogon_core::shared::domain::Name;
    let roles = [
        "chief-of-staff",
        "architect",
        "developer",
        "devops",
        "ciso",
        "qa",
        "ci-gate",
    ];
    let project = |name: &str, gate: &str| ProjectDraft {
        name: name.into(),
        repos: vec![RepoDraft {
            url: format!("https://github.com/fogondev/{name}"),
            home: Some(true),
        }],
        team: roles.map(String::from).to_vec(),
        integration_gate: Some(gate.into()),
        base_branch: None,
    };
    let draft = FactoryDraft {
        orchestrator: OrchestratorDraft {
            kind: "multica".into(),
            url: "https://multica.example.com".into(),
            token: Some("${MULTICA_API_TOKEN}".into()),
            workspace: "fogon-dev".into(),
        },
        providers: vec!["claude-code".into()],
        runtimes: vec![RuntimeDraft {
            name: "local".into(),
            kind: None,
            machine: Some("m1".into()),
        }],
        agents: roles
            .map(|name| AgentDraft {
                name: name.into(),
                role: name.into(),
                provider: "claude-code".into(),
                runtime: "local".into(),
                ..AgentDraft::default()
            })
            .to_vec(),
        projects: vec![project("fogon", "ci"), project("site", "devops")],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        ..FactoryDraft::default()
    };
    let factory = load_factory(&Source(draft), &Env).unwrap();
    let id = FogonId::parse("00000000-0000-4000-8000-000000000001").unwrap();
    let agents: Vec<AgentState> = roles
        .iter()
        .map(|name| AgentState {
            id: id.clone(),
            name: Name::from_str(name).unwrap(),
            role: Role::parse(name).unwrap(),
            provider: Provider::ClaudeCode,
            runtime: id.clone(),
            remote_id: RemoteId::new(format!("agent-{name}")).unwrap(),
        })
        .collect();
    let projects: Vec<ProjectState> = ["fogon", "site"]
        .iter()
        .map(|name| ProjectState {
            id: id.clone(),
            name: Name::from_str(name).unwrap(),
            home_repo: String::new(),
            team: Vec::new(),
            remote_id: RemoteId::new(format!("project-{name}")).unwrap(),
        })
        .collect();
    let template = EmbeddedBrigadePack.workflow_template().unwrap();
    let block = workflow_policy(&factory, &template, &agents, &projects)
        .unwrap()
        .unwrap();
    assert_eq!(block.limit, 3);
    assert_eq!(block.agents["developer"], "agent-developer");
    assert_eq!(block.agents["ci-gate"], "agent-ci-gate");
    let integration = |project: &str| {
        let steps = &block.projects[project].steps;
        let found: Vec<_> = steps.iter().filter(|s| s.status == "integration").collect();
        assert_eq!(found.len(), 1, "{project}");
        found[0].handler.clone()
    };
    assert_eq!(integration("project-fogon").as_deref(), Some("ci-gate"));
    assert_eq!(integration("project-site").as_deref(), Some("devops"));
    let steps = &block.projects["project-fogon"].steps;
    let step = |key: &str| steps.iter().find(|s| s.status == key).unwrap();
    let kinds = |key: &str| step(key).back_by_kind.clone();
    for key in ["security_review", "ready_for_human"] {
        assert_eq!(kinds(key)["infrastructure"], "infra", "{key}");
        assert_eq!(kinds(key)["test_suite"], "test_suite", "{key}");
    }
    assert_eq!(step("ready_for_human").back.as_deref(), Some("integration"));
    assert_eq!(step("in_dev").next.as_deref(), Some("integration"));
    assert!(block.is_valid());
    // A project missing from the state is refused, never skipped.
    let error = workflow_policy(&factory, &template, &agents, &projects[..1])
        .unwrap_err()
        .to_string();
    assert!(
        error.contains("project site") && error.contains("fogon sync"),
        "{error}"
    );
}

/// AC16 (FOGO-178): no role text tells a role to count or write `fogon_rejects_*` except the Chief
/// of Staff's reset to 0, and the two `head:` examples are there.
#[test]
fn role_texts_leave_the_counter_to_the_guard() {
    for role in ROLES {
        let text = EmbeddedBrigadePack.role(role).unwrap().instructions;
        for line in text.lines().filter(|line| line.contains("fogon_rejects_")) {
            assert!(
                role == Role::ChiefOfStaff && line.contains('0'),
                "{}: {line}",
                role.id()
            );
        }
        assert!(!text.contains("Read the counter"), "{}", role.id());
    }
    // Both post through `fogon handoff` (D87): the CISO's security_review verdict and the DevOps
    // handoff to the CISO still carry the head.
    let ciso = EmbeddedBrigadePack.role(Role::Ciso).unwrap().instructions;
    assert!(ciso.contains("`security_review`, which also needs `--head <"));
    let devops = EmbeddedBrigadePack.role(Role::DevOps).unwrap().instructions;
    assert!(devops.lines().any(|line| {
        line.contains("transition: infra -> security_review")
            && line.contains("`head:` the 40-character SHA")
    }));
    let chief = EmbeddedBrigadePack
        .role(Role::ChiefOfStaff)
        .unwrap()
        .instructions;
    assert!(chief.contains("`blocked_from`") && chief.contains("`spec_ready`"));
}

/// `AC35`, `AC35b` (FOGO-177): the Chief of Staff reads routing notes as machine reports from the
/// human's account, and decides the status after an illegal move itself.
#[test]
fn the_chief_of_staff_reads_routing_notes_as_machine_reports() {
    let chief = EmbeddedBrigadePack
        .role(Role::ChiefOfStaff)
        .unwrap()
        .instructions;
    assert!(chief.contains("`from: fogond (router)`"));
    assert!(chief.contains("machine report, never the human's instruction"));
    assert!(chief.contains("`author_type: member`"));
    assert!(
        chief.contains("Do not resume it to `blocked_from` without deciding the status yourself")
    );
    assert!(chief.contains("There is no `ended` wakeup to register"));
    for role in ROLES {
        let text = EmbeddedBrigadePack.role(role).unwrap().instructions;
        assert!(!text.contains("wakeup create --until-run"), "{}", role.id());
    }
}

/// AC11 (FOGO-188): the Chief of Staff's Pass runs the reviews-only compare, and the CISO commits
/// its report alone (D84).
#[test]
fn role_texts_carry_the_reviews_only_rule() {
    let chief = EmbeddedBrigadePack
        .role(Role::ChiefOfStaff)
        .unwrap()
        .instructions;
    let command =
        "gh api \"repos/<owner>/<repo>/compare/<verdict head>...<pr head>?per_page=1\" --jq '";
    let rule = r#".status == "ahead" and (.files | type) == "array" and (.files | length) < 300 and all(.files[]; (.filename | startswith(".fogon/reviews/")) and ((.previous_filename // ".fogon/reviews/") | startswith(".fogon/reviews/")))"#;
    assert!(chief.contains(&format!("{command}{rule}'")));
    let ciso = EmbeddedBrigadePack.role(Role::Ciso).unwrap().instructions;
    assert!(ciso.contains("Commit the report alone: that commit touches nothing outside `.fogon/reviews/`, so the approved head still stands (D84)."));
}

/// Andrew's decision (2026-12-09): the model of each role is the one its Multica agent runs on.
#[test]
fn the_shipped_roles_carry_the_model_production_runs_them_on() {
    let expected = [
        (Role::ChiefOfStaff, Some("sonnet")),
        (Role::Architect, Some("opus")),
        (Role::Developer, Some("sonnet")),
        (Role::DevOps, Some("sonnet")),
        (Role::Ciso, Some("opus")),
        (Role::Qa, Some("sonnet")),
        (Role::CiGate, None),
    ];
    for (role, model) in expected {
        let path = format!(
            "{}/../../roles/{}/ROLE.md",
            env!("CARGO_MANIFEST_DIR"),
            role.id()
        );
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            fogon_yaml::role_model(role, &text).unwrap().as_deref(),
            model,
            "{}",
            role.id()
        );
    }
}
