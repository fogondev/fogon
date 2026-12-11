//! `plan_sync` through its ports, with fakes (harness v2: one agent per project, D105).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use super::plan::safe;
use super::test_support::{FakeOrchestrator, FakeState};
use super::*;
use crate::factory::domain::{
    AgentProfileDraft, ChangeAction, EntityKind, Factory, FactoryDraft, HumanDraft, NewAgent,
    NewProject, NewRegistryRepo, NewRuntime, OrchestratorDraft, ProjectDraft, Provider, RemoteId,
    RepoDraft, RuntimeDraft, RuntimeKind, StateScope, Timestamp,
};
use crate::shared::domain::Name;

const TOKEN: &str = "distinctive-token-value-42";
pub(super) const FOGON: &str = "https://github.com/fogondev/fogon";
pub(super) const OTHER: &str = "https://github.com/fogondev/other";
pub(super) const WEB: &str = "https://github.com/fogondev/web";
pub(super) const MEMORY: &str = "https://github.com/fogondev/project-memory";
/// 2026-12-01 00:00 UTC.
pub(super) const DEC_1: Timestamp = Timestamp(1_796_083_200_000);

pub(super) struct Env;

/// Two skills, so a `guided` prompt has something to list.
pub(super) struct TestPack;

impl SkillPack for TestPack {
    fn skills(&self) -> Result<Vec<Skill>, SkillError> {
        Ok(["security", "qa"]
            .map(|name| Skill {
                name: name.to_owned(),
                description: format!("Load for {name} work."),
                content: format!(
                    "---\nname: {name}\ndescription: Load for {name} work.\n---\nbody"
                ),
            })
            .to_vec())
    }
}

impl Environment for Env {
    fn var(&self, name: &str) -> Option<String> {
        match name {
            "MULTICA_URL" => Some("https://multica.example.com".into()),
            "MULTICA_API_TOKEN" => Some(TOKEN.into()),
            "MULTICA_WORKSPACE" => Some("fogon-dev".into()),
            _ => None,
        }
    }
}

pub(super) struct Source(pub(super) FactoryDraft);

impl FactorySource for Source {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

pub(super) fn project_draft(name: &str, url: &str) -> ProjectDraft {
    ProjectDraft {
        name: name.into(),
        repos: vec![RepoDraft {
            url: url.into(),
            home: Some(true),
        }],
        agent_profile: Some("frontier".into()),
        ..ProjectDraft::default()
    }
}

/// One profile with a model, one project with two repositories, done criteria and Spanish.
pub(super) fn draft() -> FactoryDraft {
    let mut project = project_draft("fogon", FOGON);
    project.repos.push(RepoDraft {
        url: OTHER.into(),
        home: None,
    });
    project.done_criteria = vec!["CI is green".into()];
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
            machine: Some("m1".into()),
        }],
        allow: vec![],
        agent_profiles: vec![AgentProfileDraft {
            name: "frontier".into(),
            provider: "claude-code".into(),
            runtime: "local".into(),
            model: Some("opus".into()),
            effort: Some("high".into()),
            harness: None,
            ..AgentProfileDraft::default()
        }],
        projects: vec![project],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        memory_repo: Some(MEMORY.into()),
        attribution: None,
        stack_commands: None,
        telemetry: None,
    }
}

/// `draft()` with a second project, `web`, that uses the same profile.
pub(super) fn two_projects() -> FactoryDraft {
    let mut d = draft();
    d.projects.push(project_draft("web", WEB));
    d
}

pub(super) fn name(text: &str) -> Name {
    text.parse().unwrap()
}

pub(super) fn rid(text: &str) -> RemoteId {
    RemoteId::new(text).unwrap()
}

pub(super) fn runtime(
    id: &str,
    daemon: &str,
    name: &str,
    custom: Option<&str>,
    online: bool,
) -> LiveRuntime {
    LiveRuntime {
        id: rid(id),
        daemon_id: daemon.into(),
        name: name.into(),
        display_name: custom.unwrap_or(name).into(),
        provider: "claude".into(),
        local: true,
        online,
    }
}

/// The workflow Multica itself has: the default one, with its fixed statuses (D105).
pub(super) const DEFAULT_WORKFLOW: &str = "wf-default";

pub(super) fn default_workflow() -> LiveWorkflow {
    LiveWorkflow {
        id: rid(DEFAULT_WORKFLOW),
        name: "Default".into(),
        description: String::new(),
        is_default: true,
        project_ids: vec![],
        steps: vec![],
    }
}

fn empty_workspace() -> LiveWorkspace {
    LiveWorkspace {
        retired_status_issues: Vec::new(),
        workspace_id: "ws-1".into(),
        statuses: [
            "backlog",
            "todo",
            "in_progress",
            "in_review",
            "done",
            "cancelled",
        ]
        .map(String::from)
        .to_vec(),
        runtimes: vec![runtime(
            "rt-1",
            "01a24465-0000-7000-8000-000000000001",
            "Claude (m1)",
            None,
            true,
        )],
        workflows: vec![default_workflow()],
        ..LiveWorkspace::default()
    }
}

pub(super) struct World {
    pub(super) orchestrator: FakeOrchestrator,
    pub(super) state: FakeState,
    pub(super) factory: Factory,
    pub(super) scope: StateScope,
}

impl World {
    pub(super) fn new() -> Self {
        Self::with(draft())
    }

    pub(super) fn with(draft: FactoryDraft) -> Self {
        let factory = load_factory(&Source(draft), &Env).unwrap();
        let scope = sync_scope("multica.example.com", "fogon-dev").unwrap();
        let world = Self {
            orchestrator: FakeOrchestrator::default(),
            state: FakeState::default(),
            factory,
            scope,
        };
        *world.orchestrator.workspace.lock().unwrap() = empty_workspace();
        world
    }

    pub(super) async fn plan(&self) -> SyncPlan {
        plan_sync(&SyncContext {
            factory: &self.factory,
            state: &self.state,
            orchestrator: &self.orchestrator,
            destination: "multica.example.com",
            scope: &self.scope,
            skills: &TestPack,
        })
        .await
        .unwrap()
    }

    pub(super) fn live<R>(&self, f: impl FnOnce(&mut LiveWorkspace) -> R) -> R {
        f(&mut self.orchestrator.workspace.lock().unwrap())
    }

    /// Makes the simulated Multica and the state look as if `plan` had been applied.
    #[allow(clippy::too_many_lines)] // one arm per kind of change
    pub(super) async fn materialize(&self, plan: &SyncPlan) {
        let mut runtime_row = None;
        for (index, change) in plan.changes.iter().enumerate() {
            match &change.data {
                ChangeData::RegistryAdd { url } => {
                    self.live(|w| {
                        w.registry.push(RegistryEntry {
                            url: url.clone(),
                            raw: format!("{{\"url\":\"{url}\"}}"),
                        });
                    });
                    self.state
                        .insert_registry_repo(
                            &self.scope,
                            NewRegistryRepo {
                                url: url.clone(),
                                added_at: DEC_1,
                            },
                        )
                        .await
                        .unwrap();
                }
                ChangeData::Agent(agent) => {
                    if runtime_row.is_none() {
                        runtime_row = Some(
                            self.state
                                .insert_runtime(
                                    &self.scope,
                                    NewRuntime {
                                        name: agent.runtime.clone(),
                                        kind: RuntimeKind::Host,
                                        remote_id: rid(&agent.daemon_id),
                                    },
                                )
                                .await
                                .unwrap(),
                        );
                    }
                    let id = rid(&format!("agent-{index}"));
                    self.live(|w| {
                        w.agents.push(LiveAgent {
                            id: id.clone(),
                            name: agent.spec.name.clone(),
                            description: agent.spec.description.clone(),
                            instructions: agent.spec.instructions.clone(),
                            runtime_id: agent.spec.runtime_id.clone(),
                            model: agent.spec.model.clone(),
                        });
                    });
                    self.state
                        .insert_agent(
                            &self.scope,
                            NewAgent {
                                name: agent.name.clone(),
                                project: Some(agent.project.clone()),
                                provider: agent.provider,
                                runtime: runtime_row.clone().unwrap().id,
                                remote_id: id,
                            },
                        )
                        .await
                        .unwrap();
                }
                ChangeData::Project(project) => {
                    let id = rid(&format!("project-{}", project.name));
                    self.live(|w| {
                        w.projects.push(LiveProject {
                            id: id.clone(),
                            title: project.title.clone(),
                            workflow_id: Some(project.workflow.clone()),
                        });
                    });
                    self.orchestrator.resources.lock().unwrap().insert(
                        id.to_string(),
                        project
                            .repos
                            .iter()
                            .enumerate()
                            .map(|(i, url)| LiveResource {
                                id: rid(&format!("resource-{i}")),
                                url: url.clone(),
                            })
                            .collect(),
                    );
                    self.state
                        .insert_project(
                            &self.scope,
                            NewProject {
                                name: project.name.clone(),
                                home_repo: project.home_repo.clone(),
                                remote_id: id,
                            },
                        )
                        .await
                        .unwrap();
                }
                other => panic!("unexpected change in a fresh plan: {other:?}"),
            }
        }
    }

    pub(super) async fn synced() -> Self {
        Self::synced_with(draft()).await
    }

    pub(super) async fn synced_with(draft: FactoryDraft) -> Self {
        let world = Self::with(draft);
        let plan = world.plan().await;
        assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
        world.materialize(&plan).await;
        world
    }
}

pub(super) fn kinds(plan: &SyncPlan) -> Vec<(PlanAction, EntityKind, String)> {
    plan.changes
        .iter()
        .map(|c| (c.action, c.kind, c.subject.clone()))
        .collect()
}

fn create(kind: EntityKind, subject: &str) -> (PlanAction, EntityKind, String) {
    (PlanAction::Create, kind, subject.to_owned())
}

// ---- the plan of a factory ---------------------------------------------------------------------

#[tokio::test]
async fn an_empty_workspace_gets_one_agent_and_one_project_and_no_status_nor_workflow() {
    let plan = World::new().plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert_eq!(plan.delete_count(), 0);
    assert_eq!(
        kinds(&plan),
        [
            create(EntityKind::Repo, FOGON),
            create(EntityKind::Repo, OTHER),
            create(EntityKind::Repo, MEMORY),
            create(EntityKind::Agent, "fogon"),
            create(EntityKind::Project, "fogon"),
        ]
    );
    assert_eq!(plan.fingerprint.len(), 16);
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("agent fogon") && w.contains("CLAUDE_CONFIG_DIR"))
    );
}

#[tokio::test]
async fn a_factory_with_two_projects_plans_two_agents_one_per_project_and_no_role_agent() {
    let plan = World::with(two_projects()).plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let agents: Vec<&str> = plan
        .changes
        .iter()
        .filter(|c| c.kind == EntityKind::Agent)
        .map(|c| c.subject.as_str())
        .collect();
    assert_eq!(agents, ["fogon", "web"]);
    for change in &plan.changes {
        if let ChangeData::Agent(agent) = &change.data {
            assert_eq!(agent.project, agent.name);
        }
    }
    let projects: Vec<&str> = plan
        .changes
        .iter()
        .filter(|c| c.kind == EntityKind::Project)
        .map(|c| c.subject.as_str())
        .collect();
    assert_eq!(projects, ["fogon", "web"]);
    assert!(
        plan.changes
            .iter()
            .all(|c| !matches!(c.kind, EntityKind::Status | EntityKind::Workflow))
    );
}

#[tokio::test]
async fn a_synced_world_has_an_empty_plan() {
    let world = World::synced_with(two_projects()).await;
    let plan = world.plan().await;
    assert!(plan.changes.is_empty(), "{:?}", kinds(&plan));
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let text = plan.render();
    assert_eq!(
        text.trim_end().lines().last(),
        Some("No changes. Multica matches factory.yaml.")
    );
}

/// Multica stores no `workflow_id` for a project that uses the workspace's default workflow, even
/// after sync sends the default's id: that is bound, not a change to plan on every run.
#[tokio::test]
async fn a_project_with_no_workflow_id_uses_the_default_and_plans_nothing() {
    let world = World::synced_with(two_projects()).await;
    world.live(|w| {
        for project in &mut w.projects {
            project.workflow_id = None;
        }
    });
    let plan = world.plan().await;
    assert!(plan.changes.is_empty(), "{:?}", kinds(&plan));
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
}

#[tokio::test]
async fn the_agent_gets_the_base_prompt_the_profile_model_and_the_project_name() {
    let world = World::new();
    let plan = world.plan().await;
    let ChangeData::Agent(agent) = &plan
        .changes
        .iter()
        .find(|c| c.kind == EntityKind::Agent)
        .unwrap()
        .data
    else {
        panic!("an agent change");
    };
    assert_eq!(agent.spec.name, "fogon");
    assert_eq!(agent.spec.model.as_deref(), Some("opus"));
    assert_eq!(agent.provider, Provider::ClaudeCode);
    let project = &world.factory.projects()[0];
    let profile = world.factory.profile_of(project).unwrap();
    assert_eq!(
        agent.spec.instructions,
        base_prompt(
            project,
            profile,
            &world.factory.human().language,
            &TestPack.skills().unwrap()
        )
    );
    assert!(agent.spec.instructions.contains("Spanish"));
    assert!(agent.spec.instructions.contains("CI is green"));
}

#[tokio::test]
async fn a_changed_profile_model_or_done_criteria_updates_the_agent() {
    let world = World::synced().await;
    let mut d = draft();
    d.agent_profiles[0].model = Some("sonnet".into());
    d.projects[0].done_criteria = vec!["CI is green".into(), "docs updated".into()];
    let edited = load_factory(&Source(d), &Env).unwrap();
    let plan = plan_sync(&SyncContext {
        factory: &edited,
        state: &world.state,
        orchestrator: &world.orchestrator,
        destination: "multica.example.com",
        scope: &world.scope,
        skills: &TestPack,
    })
    .await
    .unwrap();
    assert_eq!(
        kinds(&plan),
        [(PlanAction::Update, EntityKind::Agent, "fogon".to_owned())]
    );
    let fields: Vec<&str> = plan.changes[0]
        .fields
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(fields, ["instructions", "model"]);
}

#[tokio::test]
async fn the_fingerprint_is_stable_and_covers_unprinted_values() {
    let first = World::new().plan().await;
    let second = World::new().plan().await;
    assert_eq!(first.fingerprint, second.fingerprint);

    let mut d = draft();
    d.projects[0].done_criteria = vec!["a".into()];
    let one = World::with(d.clone()).plan().await;
    d.projects[0].done_criteria = vec!["b".into()];
    let other = World::with(d).plan().await;
    assert_ne!(one.fingerprint, first.fingerprint);
    assert_ne!(one.fingerprint, other.fingerprint);
    assert_eq!(
        one.render(),
        other.render().replace(&other.fingerprint, &one.fingerprint)
    );
}

// ---- blockers ----------------------------------------------------------------------------------

#[tokio::test]
async fn a_runtime_without_a_match_is_a_blocker() {
    let world = World::new();
    world.live(|w| w.runtimes.clear());
    let plan = world.plan().await;
    assert_eq!(
        plan.blockers,
        [
            "runtime local has no claude-code runtime on machine m1 in Multica; start the Multica daemon there (multica daemon start)"
        ]
    );
    assert!(plan.changes.iter().all(|c| c.kind != EntityKind::Agent));
    assert!(!plan.render().contains("Plan fingerprint"));
}

#[tokio::test]
async fn two_matches_are_a_blocker_naming_both() {
    let world = World::new();
    world.live(|w| {
        w.runtimes.push(runtime(
            "rt-2",
            "daemon-2",
            "Claude (m1)",
            Some("Mine"),
            true,
        ));
    });
    let plan = world.plan().await;
    assert_eq!(plan.blockers.len(), 1);
    assert!(plan.blockers[0].contains("\"Claude (m1)\" (id rt-1)"));
    assert!(plan.blockers[0].contains("\"Mine\" (id rt-2)"));
}

#[tokio::test]
async fn a_runtime_without_machine_is_a_blocker_and_no_memory_repo_is_not() {
    let mut d = draft();
    d.runtimes[0].machine = None;
    d.memory_repo = None;
    let plan = World::with(d).plan().await;
    assert_eq!(plan.blockers.len(), 1, "{:?}", plan.blockers);
    assert!(plan.blockers[0].contains("runtime local needs 'machine'"));
}

#[tokio::test]
async fn a_create_that_collides_with_an_unmanaged_name_is_a_blocker() {
    let world = World::new();
    world.live(|w| {
        w.agents.push(LiveAgent {
            id: rid("hand-made"),
            name: " fogon ".into(),
            description: String::new(),
            instructions: String::new(),
            runtime_id: rid("rt-1"),
            model: None,
        });
        w.projects.push(LiveProject {
            id: rid("hand-project"),
            title: "fogon".into(),
            workflow_id: None,
        });
    });
    let plan = world.plan().await;
    assert!(plan.blockers.contains(&"Multica already has an agent named \"fogon\" that Fogón does not manage; adopt it with 'fogon adopt agent fogon <id>' or rename one of them".to_owned()), "{:?}", plan.blockers);
    assert!(
        plan.blockers
            .iter()
            .any(|b| b.starts_with("Multica already has a project titled"))
    );
    assert!(plan.changes.iter().all(|c| c.kind != EntityKind::Project));
}

#[tokio::test]
async fn a_workspace_without_a_default_workflow_is_a_blocker() {
    let world = World::new();
    world.live(|w| w.workflows.clear());
    let plan = world.plan().await;
    assert_eq!(plan.blockers.len(), 1, "{:?}", plan.blockers);
    assert!(plan.blockers[0].contains("no default workflow"));
}

#[tokio::test]
async fn an_offline_runtime_is_a_warning() {
    let world = World::new();
    world.live(|w| w.runtimes[0].online = false);
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert!(plan.warnings.iter().any(|w| w
        == "runtime \"Claude (m1)\" is offline; its agents will not run until the daemon is back"));
}

#[tokio::test]
async fn unmanaged_entities_are_never_touched() {
    let world = World::synced().await;
    world.live(|w| {
        w.agents.push(LiveAgent {
            id: rid("u-agent"),
            name: "someone else".into(),
            description: String::new(),
            instructions: String::new(),
            runtime_id: rid("rt-1"),
            model: None,
        });
        w.projects.push(LiveProject {
            id: rid("u-project"),
            title: "other project".into(),
            workflow_id: None,
        });
        w.registry.push(RegistryEntry {
            url: "https://github.com/someone/else".into(),
            raw: "{}".into(),
        });
    });
    world
        .orchestrator
        .resources
        .lock()
        .unwrap()
        .entry("project-fogon".into())
        .and_modify(|r| {
            r.push(LiveResource {
                id: rid("res-x"),
                url: "https://github.com/hand/attached".into(),
            });
        });
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    // The hand-attached `github_repo` resource of a managed project IS planned for detaching (D1);
    // everything unmanaged is not.
    assert_eq!(
        kinds(&plan),
        vec![(
            PlanAction::Delete,
            EntityKind::Repo,
            "https://github.com/hand/attached".to_owned()
        )]
    );
}

#[tokio::test]
async fn the_custom_name_is_never_used_to_match() {
    let world = World::new();
    world.live(|w| {
        w.runtimes = vec![runtime(
            "rt-x",
            "daemon-x",
            "Claude (other)",
            Some("Claude (m1)"),
            true,
        )];
    });
    let plan = world.plan().await;
    assert_eq!(plan.blockers.len(), 1);
    assert!(plan.blockers[0].starts_with("runtime local has no claude-code runtime on machine m1"));
}

#[tokio::test]
async fn a_bound_runtime_that_moves_to_another_daemon_is_a_blocker() {
    let world = World::synced().await;
    world.live(|w| {
        w.runtimes = vec![runtime("rt-2", "daemon-2", "Claude (m1)", None, true)];
    });
    let plan = world.plan().await;
    assert_eq!(
        plan.blockers,
        [
            "runtime local now resolves to another machine (daemon 01a24465-0000-7000-8000-000000000001 → daemon-2); check it and accept with 'fogon adopt runtime local daemon-2'"
        ]
    );
}

#[tokio::test]
async fn a_row_whose_id_is_not_in_the_snapshot_is_planned_as_a_create() {
    let world = World::synced().await;
    let row = world.state.agents(&world.scope).await.unwrap().remove(0);
    world.live(|w| w.agents.retain(|a| a.id != row.remote_id));
    let plan = world.plan().await;
    let creates: Vec<_> = plan
        .changes
        .iter()
        .filter(|c| c.kind == EntityKind::Agent)
        .collect();
    assert_eq!(creates.len(), 1, "{:?}", kinds(&plan));
    assert_eq!(creates[0].action, PlanAction::Create);
    assert!(creates[0].remote_id.is_none());
    assert!(world.orchestrator.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn urls_are_compared_after_normalization_and_path_case_is_kept() {
    let world = World::synced().await;
    world.live(|w| {
        for entry in &mut w.registry {
            if entry.url == FOGON {
                entry.url = "https://GitHub.com/fogondev/fogon.git/".into();
            }
        }
    });
    world
        .orchestrator
        .resources
        .lock()
        .unwrap()
        .entry("project-fogon".into())
        .and_modify(|r| {
            r[0].url = "https://GitHub.com/fogondev/fogon.git/".into();
        });
    let plan = world.plan().await;
    assert!(plan.changes.is_empty(), "{:?}", kinds(&plan));

    world
        .orchestrator
        .resources
        .lock()
        .unwrap()
        .entry("project-fogon".into())
        .and_modify(|r| {
            r[0].url = "https://github.com/fogondev/Fogon".into();
        });
    let got = kinds(&world.plan().await);
    assert!(
        got.contains(&(
            PlanAction::Delete,
            EntityKind::Repo,
            "https://github.com/fogondev/Fogon".to_owned()
        )),
        "{got:?}"
    );
    assert!(
        got.contains(&(PlanAction::Update, EntityKind::Project, "fogon".to_owned())),
        "{got:?}"
    );
}

// ---- leaving the old brigade (D105): the human confirms every delete ----------------------------

/// A world that was synced by the old brigade: role agents on a team, and a workflow of the project.
#[allow(clippy::too_many_lines)] // one fixture, told step by step
pub(super) async fn brigade_world() -> World {
    let world = World::new();
    let rt = world
        .state
        .insert_runtime(
            &world.scope,
            NewRuntime {
                name: name("local"),
                kind: RuntimeKind::Host,
                remote_id: rid("01a24465-0000-7000-8000-000000000001"),
            },
        )
        .await
        .unwrap();
    for role in ["chief-of-staff", "developer"] {
        let remote = rid(&format!("old-{role}"));
        world.live(|w| {
            w.agents.push(LiveAgent {
                id: remote.clone(),
                name: role.into(),
                description: String::new(),
                instructions: String::new(),
                runtime_id: rid("rt-1"),
                model: None,
            });
        });
        world
            .state
            .insert_agent(
                &world.scope,
                NewAgent {
                    name: name(role),
                    project: None,
                    provider: Provider::ClaudeCode,
                    runtime: rt.id.clone(),
                    remote_id: remote,
                },
            )
            .await
            .unwrap();
    }
    world.live(|w| {
        w.workflows.push(LiveWorkflow {
            id: rid("old-flow"),
            name: "Fogón brigade (fogon)".into(),
            description: String::new(),
            is_default: false,
            project_ids: vec![rid("project-fogon")],
            steps: vec![],
        });
        w.projects.push(LiveProject {
            id: rid("project-fogon"),
            title: "fogon".into(),
            workflow_id: Some(rid("old-flow")),
        });
    });
    world.orchestrator.resources.lock().unwrap().insert(
        "project-fogon".into(),
        vec![
            LiveResource {
                id: rid("r-1"),
                url: FOGON.into(),
            },
            LiveResource {
                id: rid("r-2"),
                url: OTHER.into(),
            },
        ],
    );
    let project = world
        .state
        .insert_project(
            &world.scope,
            NewProject {
                name: name("fogon"),
                home_repo: FOGON.into(),
                remote_id: rid("project-fogon"),
            },
        )
        .await
        .unwrap();
    world
        .state
        .insert_workflow(
            &world.scope,
            crate::factory::domain::NewWorkflow {
                project: project.id,
                remote_id: rid("old-flow"),
            },
        )
        .await
        .unwrap();
    world
}

#[tokio::test]
async fn the_old_brigade_is_planned_as_deletes_the_human_confirms_and_the_project_moves_to_the_default_workflow()
 {
    let world = brigade_world().await;
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let got = kinds(&plan);
    assert!(got.contains(&create(EntityKind::Agent, "fogon")), "{got:?}");
    for role in ["chief-of-staff", "developer"] {
        assert!(
            got.contains(&(PlanAction::Delete, EntityKind::Agent, role.to_owned())),
            "{got:?}"
        );
    }
    assert!(got.contains(&(PlanAction::Delete, EntityKind::Workflow, "fogon".to_owned())));
    let project = plan
        .changes
        .iter()
        .find(|c| c.kind == EntityKind::Project)
        .unwrap();
    assert_eq!(project.action, PlanAction::Update);
    let fields: Vec<&str> = project.fields.iter().map(|f| f.name.as_str()).collect();
    assert!(fields.contains(&"workflow"), "{fields:?}");
    // Nothing archives them without the human: the plan has deletes to confirm.
    assert_eq!(plan.delete_count(), 3);
    // The plan text lists them, so the human reads what they confirm.
    let text = plan.render();
    assert!(
        text.contains("chief-of-staff") && text.contains("developer"),
        "{text}"
    );
}

#[tokio::test]
async fn a_project_agent_named_like_a_tracked_brigade_agent_is_a_blocker() {
    let world = World::new();
    let rt = world
        .state
        .insert_runtime(
            &world.scope,
            NewRuntime {
                name: name("local"),
                kind: RuntimeKind::Host,
                remote_id: rid("01a24465-0000-7000-8000-000000000001"),
            },
        )
        .await
        .unwrap();
    world
        .state
        .insert_agent(
            &world.scope,
            NewAgent {
                name: name("fogon"),
                project: None,
                provider: Provider::ClaudeCode,
                runtime: rt.id,
                remote_id: rid("old"),
            },
        )
        .await
        .unwrap();
    let plan = world.plan().await;
    assert!(
        plan.blockers
            .iter()
            .any(|b| b.contains("old brigade has the name of project fogon")),
        "{:?}",
        plan.blockers
    );
}

#[tokio::test]
async fn archiving_an_agent_used_by_an_unmanaged_workflow_is_a_blocker() {
    let world = brigade_world().await;
    world.live(|w| {
        w.workflows.push(LiveWorkflow {
            id: rid("hand-flow"),
            name: "mine".into(),
            description: String::new(),
            is_default: false,
            project_ids: vec![],
            steps: vec![WorkflowStep {
                status_key: "todo".into(),
                handler: Some(rid("old-developer")),
                instructions: String::new(),
                next_status_key: None,
                back_status_key: None,
            }],
        });
    });
    let plan = world.plan().await;
    assert!(
        plan.blockers
            .iter()
            .any(|b| b.contains("agent developer cannot be archived")),
        "{:?}",
        plan.blockers
    );
}

#[test]
fn dates_are_utc_civil_dates() {
    assert_eq!(plan::date_of(DEC_1), "2026-12-01");
    assert_eq!(plan::date_of(Timestamp(0)), "1970-01-01");
    assert_eq!(plan::date_of(Timestamp(951_782_400_000)), "2000-02-29");
}

#[test]
fn change_actions_of_the_state_include_adopt_and_forget() {
    assert_eq!(ChangeAction::Adopted.id(), "adopted");
    assert_eq!(ChangeAction::Forgotten.id(), "forgotten");
}

#[test]
fn sync_errors_have_one_line_messages() {
    let e = SyncError::FingerprintMismatch {
        expected: "a".into(),
        current: "b".into(),
    };
    assert_eq!(
        e.to_string(),
        "the plan changed since it was reviewed (expected a, now b); run 'fogon sync' again (a plan from another Fogón version never matches)"
    );
    assert_eq!(
        SyncError::DeletesNotConfirmed(2).to_string(),
        "the plan deletes 2 entities; review them and add --confirm-deletes"
    );
    assert_eq!(
        SyncError::Blocked(vec!["a".into(), "b".into()]).to_string(),
        "the plan is blocked: a; b"
    );
}

#[test]
fn safe_quotes_every_hidden_character() {
    assert_eq!(safe("plain text"), "plain text");
    for hidden in ['\u{e0041}', '\u{2060}', '\u{feff}', '\u{2028}', '\u{fe0f}'] {
        let shown = safe(&format!("a{hidden}b"));
        assert!(shown.starts_with('"'), "{shown}");
        assert!(!shown.contains(hidden), "{shown}");
    }
}

#[tokio::test]
async fn a_guided_profile_syncs_the_guided_prompt_with_the_skills_of_the_pack() {
    let mut d = draft();
    d.agent_profiles[0].harness = Some("guided".into());
    let factory = load_factory(&Source(d), &Env).unwrap();
    let world = World::new();
    let plan = plan_sync(&SyncContext {
        factory: &factory,
        state: &world.state,
        orchestrator: &world.orchestrator,
        destination: "multica.example.com",
        scope: &world.scope,
        skills: &TestPack,
    })
    .await
    .unwrap();
    let ChangeData::Agent(agent) = &plan
        .changes
        .iter()
        .find(|c| c.kind == EntityKind::Agent)
        .unwrap()
        .data
    else {
        panic!("an agent change");
    };
    let text = &agent.spec.instructions;
    assert!(text.contains("## How to work") && text.contains("Do not start sub-agents"));
    assert!(text.contains("- security: Load for security work.\n"));
    // The model did not change the choice: the explicit value won over the default rule.
    assert!(text.contains("## Final report"));
}
