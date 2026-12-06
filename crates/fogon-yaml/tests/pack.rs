//! Contract tests of the embedded brigade pack (AC2).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)] // test code may panic

use fogon_core::factory::application::{BrigadePack, desired_workflow, placeholders};
use fogon_core::factory::application::{
    Environment, FactorySource, FactorySourceError, load_factory,
};
use fogon_core::factory::domain::{FactoryDraft, Role};
use fogon_yaml::EmbeddedBrigadePack;

const ROLES: [Role; 5] = [
    Role::ChiefOfStaff,
    Role::Architect,
    Role::Developer,
    Role::DevOps,
    Role::Ciso,
];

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
            "integration",
            "security_review",
            "ready_for_human",
            "blocked",
            "done",
            "cancelled"
        ]
    );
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
    // Only the four documented placeholders.
    let mut used = placeholders(&template.preamble);
    used.sort();
    used.dedup();
    assert_eq!(
        used,
        ["human_language", "memory_repo", "project", "project_repo"]
    );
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
        agents: ["chief-of-staff", "architect", "developer", "devops", "ciso"]
            .map(agent)
            .to_vec(),
        projects: vec![ProjectDraft {
            name: "fogon".into(),
            repos: vec![RepoDraft {
                url: "https://github.com/fogondev/fogon".into(),
                home: Some(true),
            }],
            team: ["chief-of-staff", "architect", "developer", "devops", "ciso"]
                .map(String::from)
                .to_vec(),
        }],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        memory_repo: Some("https://github.com/fogondev/brigade-memory".into()),
        attribution: None,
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
    let preamble = "Project: fogon. Check out the project repository with `multica repo checkout https://github.com/fogondev/fogon` (add `--ref fogon/<issue-key>` once that branch exists) and your role memory with `multica repo checkout https://github.com/fogondev/brigade-memory` (read only: `roles/<your role>/MEMORY.md`). Read `.fogon/scope.md` of the project repository before anything else: it has the project's stack, rules and definition of done. Write comment files under `.fogon/tmp/` in the run directory. The human reads and writes Spanish: every message addressed to the human has its body in Spanish (D45); everything else stays in English. Follow your role instructions; this step tells you what to do now.";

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
