//! Contract tests of the embedded brigade pack (AC2).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use fogon_core::factory::application::{BrigadePack, desired_workflow, placeholders};
use fogon_core::factory::application::{
    Environment, FactorySource, FactorySourceError, load_factory,
};
use fogon_core::factory::domain::{FactoryDraft, Role};
use fogon_yaml::EmbeddedBrigadePack;

const ROLES: [Role; 6] = Role::ALL;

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

/// Only the QA policy carries the `fogon qa run` entry.
#[test]
fn only_the_qa_role_may_run_the_qa_runner() {
    for role in Role::ALL {
        let commands = EmbeddedBrigadePack.role(role).unwrap().permissions.commands;
        assert_eq!(
            commands.iter().any(|c| c.starts_with("fogon")),
            role == Role::Qa,
            "{}",
            role.id()
        );
    }
}

/// AC20: the front matter transitions of the roles that hand off to and from QA.
#[test]
fn the_handoff_transitions_go_through_qa() {
    let front = |role: Role| {
        let text = EmbeddedBrigadePack.role(role).unwrap().instructions;
        let end = text.find("\n---\n").unwrap();
        text[..end].to_owned()
    };
    assert!(front(Role::Qa).contains("done: { test_suite: integration }"));
    assert!(front(Role::Qa).contains("receives: [test_suite]"));
    assert!(front(Role::DevOps).contains("approve: { integration: qa }"));
    assert!(front(Role::Ciso).contains("security_review: ready_for_human"));
    let ciso = EmbeddedBrigadePack.role(Role::Ciso).unwrap().instructions;
    assert!(ciso.contains("`.fogon/reviews/<issue-key>-qa.md`"));
    let chief = EmbeddedBrigadePack
        .role(Role::ChiefOfStaff)
        .unwrap()
        .instructions;
    assert!(chief.contains("`NOT RUN`") && chief.contains("fogon_rejects_qa"));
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
    assert!(
        step("security_review")
            .instructions
            .contains("or to infra when its metadata `fogon_kind` is `infrastructure`")
    );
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
    assert!(!devops.contains("integration -> security_review"));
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
            "qa",
            "security_review",
            "ready_for_human",
            "blocked",
            "done",
            "cancelled"
        ]
    );
    // AC16: integration -> qa -> security_review, QA back to in_dev, shown as `QA`.
    let step = |key: &str| template.steps.iter().find(|s| s.status_key == key).unwrap();
    // AC39: `test_suite` is handled by QA automation and goes to integration.
    assert_eq!(step("test_suite").handler, Some(Role::Qa));
    assert_eq!(
        step("test_suite").status_name.as_deref(),
        Some("Test suite")
    );
    assert_eq!(
        step("test_suite").next_status_key.as_deref(),
        Some("integration")
    );
    assert_eq!(step("integration").next_status_key.as_deref(), Some("qa"));
    assert_eq!(step("qa").handler, Some(Role::Qa));
    assert_eq!(step("qa").status_name.as_deref(), Some("QA"));
    assert_eq!(
        step("qa").next_status_key.as_deref(),
        Some("security_review")
    );
    assert_eq!(step("qa").back_status_key.as_deref(), Some("in_dev"));
    assert!(
        step("security_review")
            .instructions
            .contains("`.fogon/reviews/<issue-key>-qa.md`")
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
    let mut unique = keys.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), keys.len());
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
            ]
            .map(String::from)
            .to_vec(),
        }],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        memory_repo: Some("https://github.com/fogondev/brigade-memory".into()),
        attribution: None,
        stack_commands: None,
        telemetry: None,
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
            "{preamble}\n\nImplement the spec on the branch fogon/<issue-key> against the contract, test first. Before writing code, estimate its size as your instructions say and stop to ask for a split when it is too big. Run every local check, push, open or update the draft pull request, post the handoff to DevOps and move the issue to integration."
        )
    );
    let design = &workflow.steps[3];
    assert_eq!(design.back_status_key.as_deref(), Some("spec_ready"));
}
