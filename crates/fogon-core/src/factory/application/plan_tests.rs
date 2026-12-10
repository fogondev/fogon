//! `plan_sync` through its ports, with fakes (AC3–AC8, AC24–AC26).

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::collections::HashMap;

use super::plan::safe;
use super::test_support::{FakeOrchestrator, FakePack, FakeState};
use super::*;
use crate::factory::domain::{
    AgentDraft, ChangeAction, EntityKind, Factory, FactoryDraft, FogonId, HumanDraft, NewAgent,
    NewProject, NewRegistryRepo, NewRuntime, NewWorkflow, OrchestratorDraft, ProjectDraft,
    Provider, RemoteId, RepoDraft, Role, RuntimeDraft, RuntimeKind, StateScope, Timestamp,
};
use crate::shared::domain::Name;

const TOKEN: &str = "distinctive-token-value-42";
pub(super) const FOGON: &str = "https://github.com/fogondev/fogon";
pub(super) const OTHER: &str = "https://github.com/fogondev/other";
pub(super) const MEMORY: &str = "https://github.com/fogondev/brigade-memory";
/// 2026-12-01 00:00 UTC.
pub(super) const DEC_1: Timestamp = Timestamp(1_796_083_200_000);

pub(super) struct Env;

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

pub(super) fn agent_draft(name: &str, role: &str) -> AgentDraft {
    AgentDraft {
        name: name.into(),
        role: role.into(),
        provider: "claude-code".into(),
        runtime: "local".into(),
        ..AgentDraft::default()
    }
}

pub(super) fn draft() -> FactoryDraft {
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
        agents: vec![
            agent_draft("chief-of-staff", "chief-of-staff"),
            agent_draft("architect", "architect"),
            agent_draft("developer", "developer"),
            agent_draft("devops", "devops"),
            agent_draft("ciso", "ciso"),
        ],
        projects: vec![ProjectDraft {
            name: "fogon".into(),
            repos: vec![
                RepoDraft {
                    url: FOGON.into(),
                    home: Some(true),
                },
                RepoDraft {
                    url: OTHER.into(),
                    home: None,
                },
            ],
            team: ["chief-of-staff", "architect", "developer", "devops", "ciso"]
                .map(String::from)
                .to_vec(),
            integration_gate: Some("devops".into()),
            base_branch: None,
        }],
        human: Some(HumanDraft {
            language: Some("es".into()),
        }),
        memory_repo: Some(MEMORY.into()),
        attribution: None,
        stack_commands: None,
        telemetry: None,
        routing: None,
    }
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

fn empty_workspace() -> LiveWorkspace {
    LiveWorkspace {
        retired_status_issues: Vec::new(),
        workspace_id: "ws-1".into(),
        statuses: ["backlog", "todo", "blocked", "done", "cancelled"]
            .map(String::from)
            .to_vec(),
        runtimes: vec![runtime(
            "rt-1",
            "01a24465-0000-7000-8000-000000000001",
            "Claude (m1)",
            None,
            true,
        )],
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
            pack: &FakePack,
            state: &self.state,
            orchestrator: &self.orchestrator,
            destination: "multica.example.com",
            scope: &self.scope,
        })
        .await
        .unwrap()
    }

    pub(super) fn live<R>(&self, f: impl FnOnce(&mut LiveWorkspace) -> R) -> R {
        f(&mut self.orchestrator.workspace.lock().unwrap())
    }

    /// Makes the simulated Multica and the state look as if `plan` had been applied.
    #[allow(clippy::too_many_lines)] // one arm per kind of change; splitting it hides the shape
    async fn materialize(&self, plan: &SyncPlan) {
        let mut agent_ids: HashMap<Name, RemoteId> = HashMap::new();
        let mut runtime_row = None;
        let mut workflow_ids: HashMap<Name, RemoteId> = HashMap::new();
        for (index, change) in plan.changes.iter().enumerate() {
            match &change.data {
                ChangeData::Status(status) => {
                    self.live(|w| w.statuses.push(status.key.clone()));
                }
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
                    agent_ids.insert(agent.name.clone(), id.clone());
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
                                role: agent.role,
                                provider: agent.provider,
                                runtime: runtime_row.clone().unwrap().id,
                                remote_id: id,
                            },
                        )
                        .await
                        .unwrap();
                }
                ChangeData::Workflow(workflow) => {
                    let id = rid(&format!("workflow-{index}"));
                    workflow_ids.insert(workflow.project.clone(), id.clone());
                    let steps = workflow
                        .desired
                        .steps
                        .iter()
                        .map(|step| WorkflowStep {
                            status_key: step.status_key.clone(),
                            handler: step.handler.as_ref().map(|h| agent_ids[h].clone()),
                            instructions: step.instructions.clone(),
                            next_status_key: step.next_status_key.clone(),
                            back_status_key: step.back_status_key.clone(),
                        })
                        .collect();
                    self.live(|w| {
                        w.workflows.push(LiveWorkflow {
                            id,
                            name: workflow.desired.name.clone(),
                            description: workflow.desired.description.clone(),
                            is_default: false,
                            project_ids: vec![rid(&format!("project-{}", workflow.project))],
                            steps,
                        });
                    });
                }
                ChangeData::Project(project) => {
                    let id = rid(&format!("project-{}", project.name));
                    self.live(|w| {
                        w.projects.push(LiveProject {
                            id: id.clone(),
                            title: project.title.clone(),
                            workflow_id: Some(workflow_ids[&project.name].clone()),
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
                    let mut team = Vec::new();
                    for member in &project.team {
                        team.push(
                            self.state
                                .agent(&self.scope, member)
                                .await
                                .unwrap()
                                .unwrap()
                                .id,
                        );
                    }
                    let row = self
                        .state
                        .insert_project(
                            &self.scope,
                            NewProject {
                                name: project.name.clone(),
                                home_repo: project.home_repo.clone(),
                                team,
                                remote_id: id,
                            },
                        )
                        .await
                        .unwrap();
                    self.state
                        .insert_workflow(
                            &self.scope,
                            NewWorkflow {
                                project: row.id,
                                remote_id: workflow_ids[&project.name].clone(),
                            },
                        )
                        .await
                        .unwrap();
                }
                other => panic!("unexpected change in a fresh plan: {other:?}"),
            }
        }
    }

    async fn synced() -> Self {
        let world = Self::new();
        let plan = world.plan().await;
        assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
        world.materialize(&plan).await;
        world
    }
}

fn kinds(plan: &SyncPlan) -> Vec<(PlanAction, EntityKind, String)> {
    plan.changes
        .iter()
        .map(|c| (c.action, c.kind, c.subject.clone()))
        .collect()
}

// ---- AC3 -------------------------------------------------------------------------------------

#[tokio::test]
async fn ac3_an_empty_workspace_gets_everything_in_apply_order() {
    let plan = World::new().plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert_eq!(plan.delete_count(), 0);
    let got = kinds(&plan);
    let want: Vec<(PlanAction, EntityKind, String)> = [
        (EntityKind::Status, "spec_ready"),
        (EntityKind::Status, "in_dev"),
        (EntityKind::Status, "integration"),
        (EntityKind::Status, "security_review"),
        (EntityKind::Repo, FOGON),
        (EntityKind::Repo, OTHER),
        (EntityKind::Repo, MEMORY),
        (EntityKind::Agent, "chief-of-staff"),
        (EntityKind::Agent, "architect"),
        (EntityKind::Agent, "developer"),
        (EntityKind::Agent, "devops"),
        (EntityKind::Agent, "ciso"),
        (EntityKind::Workflow, "fogon"),
        (EntityKind::Project, "fogon"),
    ]
    .into_iter()
    .map(|(kind, subject)| (PlanAction::Create, kind, subject.to_owned()))
    .collect();
    assert_eq!(got, want);
    assert_eq!(plan.fingerprint.len(), 16);
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("chief-of-staff") && w.contains("multica agent env"))
    );
}

#[tokio::test]
async fn ac3_a_synced_world_has_an_empty_plan() {
    let world = World::synced().await;
    let plan = world.plan().await;
    assert!(plan.changes.is_empty(), "{:?}", kinds(&plan));
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let text = plan.render();
    assert!(text.contains("No changes. Multica matches factory.yaml."));
    assert!(!text.contains("Plan fingerprint"), "{text}");
    assert_eq!(
        text.trim_end().lines().last(),
        Some("No changes. Multica matches factory.yaml.")
    );
}

// ---- AC4 -------------------------------------------------------------------------------------

#[tokio::test]
async fn ac4_the_agent_is_the_role_document_and_the_personality_block_is_exact() {
    let mut d = draft();
    d.agents[0].display_name = Some("  Chief of Staff ".into());
    d.agents[1].personality = Some("Calm and direct.".into());
    d.agents[1].strictness = Some("high".into());
    d.agents[2].autonomy = Some("low".into());
    let factory = load_factory(&Source(d), &Env).unwrap();
    let chief = desired_agent(&factory.agents()[0], &FakePack).unwrap();
    assert_eq!(chief.display_name, "Chief of Staff");
    assert_eq!(chief.description, "The chief-of-staff role");
    assert_eq!(
        chief.instructions,
        "---\nid: chief-of-staff\n---\n# Instructions for chief-of-staff\n"
    );
    let architect = desired_agent(&factory.agents()[1], &FakePack).unwrap();
    assert_eq!(architect.display_name, "architect");
    assert_eq!(
        architect.instructions,
        "---\nid: architect\n---\n# Instructions for architect\n\n\n## Personality (from factory.yaml)\n\nCalm and direct.\n\n- Autonomy: medium\n- Verbosity: medium\n- Strictness: high\n"
    );
    let developer = desired_agent(&factory.agents()[2], &FakePack).unwrap();
    assert!(developer.instructions.ends_with(
        "\n\n## Personality (from factory.yaml)\n\n- Autonomy: low\n- Verbosity: medium\n- Strictness: medium\n"
    ));
}

#[test]
fn the_preamble_is_rendered_in_one_pass() {
    assert_eq!(
        render_preamble(
            "{project} {project_repo} {memory_repo} {human_language} {unknown} {",
            "p",
            "https://x/{memory_repo}",
            "m",
            "Spanish"
        ),
        "p https://x/{memory_repo} m Spanish {unknown} {"
    );
    assert_eq!(
        placeholders("a {project} b {memory_repo} {Not} {a b} {"),
        ["project", "memory_repo"]
    );
}

#[test]
fn a_missing_status_is_created_with_the_catalog_style() {
    let status = new_status("spec_ready");
    assert_eq!(status.name, "Spec ready");
    assert_eq!(status.category, "started");
    assert_eq!(status.color, "#3b82f6");
    assert_eq!(new_status("").name, "");
}

// ---- AC5 -------------------------------------------------------------------------------------

#[tokio::test]
async fn ac5_the_fingerprint_is_stable_and_covers_unprinted_values() {
    let first = World::new().plan().await;
    let second = World::new().plan().await;
    assert_eq!(first.fingerprint, second.fingerprint);

    let mut d = draft();
    d.agents[1].personality = Some("a".into());
    let one = World::with(d.clone()).plan().await;
    d.agents[1].personality = Some("b".into());
    let other = World::with(d).plan().await;
    assert_ne!(one.fingerprint, first.fingerprint);
    assert_ne!(one.fingerprint, other.fingerprint);
    assert_eq!(
        one.render(),
        other.render().replace(&other.fingerprint, &one.fingerprint)
    );
}

// ---- AC6 -------------------------------------------------------------------------------------

#[tokio::test]
async fn ac6_a_runtime_without_a_match_is_a_blocker() {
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
async fn ac6_two_matches_are_a_blocker_naming_both() {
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
    assert!(
        plan.blockers[0].contains("\"Claude (m1)\" (id rt-1)"),
        "{}",
        plan.blockers[0]
    );
    assert!(
        plan.blockers[0].contains("\"Mine\" (id rt-2)"),
        "{}",
        plan.blockers[0]
    );
}

#[tokio::test]
async fn ac6_a_runtime_without_machine_and_a_factory_without_memory_repo_are_blockers() {
    let mut d = draft();
    d.runtimes[0].machine = None;
    d.memory_repo = None;
    let plan = World::with(d).plan().await;
    assert_eq!(plan.blockers.len(), 2, "{:?}", plan.blockers);
    assert!(
        plan.blockers
            .iter()
            .any(|b| b.contains("runtime local needs 'machine'"))
    );
    assert!(plan.blockers.iter().any(|b| b.contains("no memory.repo")));
    assert!(plan.changes.iter().all(|c| c.kind != EntityKind::Workflow));
}

#[tokio::test]
async fn ac6_a_team_needs_exactly_one_agent_per_handler_role() {
    let mut d = draft();
    d.agents.push(agent_draft("developer-2", "developer"));
    d.projects[0].team.push("developer-2".into());
    d.projects[0].team.retain(|member| member != "ciso");
    let plan = World::with(d).plan().await;
    assert!(plan.blockers.contains(
        &"project fogon: the workflow needs exactly one developer in the team (found 2)".to_owned()
    ));
    assert!(plan.blockers.contains(
        &"project fogon: the workflow needs exactly one ciso in the team (found 0)".to_owned()
    ));
}

#[tokio::test]
async fn ac6_a_create_that_collides_with_an_unmanaged_name_is_a_blocker() {
    let world = World::new();
    world.live(|w| {
        w.agents.push(LiveAgent {
            id: rid("hand-made"),
            name: " architect ".into(),
            description: String::new(),
            instructions: String::new(),
            runtime_id: rid("rt-1"),
            model: None,
        });
        w.workflows.push(LiveWorkflow {
            id: rid("hand-wf"),
            name: "Fogón brigade (fogon)".into(),
            description: String::new(),
            is_default: false,
            project_ids: vec![],
            steps: vec![],
        });
        w.projects.push(LiveProject {
            id: rid("hand-project"),
            title: "fogon".into(),
            workflow_id: None,
        });
    });
    let plan = world.plan().await;
    assert!(plan.blockers.contains(&"Multica already has an agent named \"architect\" that Fogón does not manage; adopt it with 'fogon adopt agent architect <id>' or rename one of them".to_owned()), "{:?}", plan.blockers);
    assert!(
        plan.blockers
            .iter()
            .any(|b| b.starts_with("Multica already has a workflow named"))
    );
    assert!(plan.changes.iter().all(|c| c.kind != EntityKind::Project));
}

#[tokio::test]
async fn ac6_archiving_an_agent_used_by_an_unmanaged_workflow_is_a_blocker() {
    let world = World::synced().await;
    world.live(|w| {
        w.workflows.push(LiveWorkflow {
            id: rid("other-wf"),
            name: "fogon.dev flow".into(),
            description: String::new(),
            is_default: false,
            project_ids: vec![],
            steps: vec![WorkflowStep {
                status_key: "todo".into(),
                handler: Some(rid("agent-9")),
                instructions: String::new(),
                next_status_key: None,
                back_status_key: None,
            }],
        });
    });
    // ciso (agent-?) leaves the factory.
    let ciso_remote = world
        .state
        .agent(&world.scope, &name("ciso"))
        .await
        .unwrap()
        .unwrap()
        .remote_id;
    world.live(|w| {
        w.workflows.last_mut().unwrap().steps[0].handler = Some(ciso_remote.clone());
    });
    let mut d = draft();
    d.agents.retain(|a| a.name != "ciso");
    d.projects[0].team.retain(|m| m != "ciso");
    let world2 = World::with(d);
    // Reuse the state and the simulated Multica of the synced world.
    *world2.orchestrator.workspace.lock().unwrap() = world.live(|w| w.clone());
    *world2.orchestrator.resources.lock().unwrap() =
        world.orchestrator.resources.lock().unwrap().clone();
    for row in world.state.agents(&world.scope).await.unwrap() {
        world2
            .state
            .insert_agent(
                &world2.scope,
                NewAgent {
                    name: row.name,
                    role: row.role,
                    provider: row.provider,
                    runtime: FogonId::parse("00000000-0000-7000-8000-000000000001").unwrap(),
                    remote_id: row.remote_id,
                },
            )
            .await
            .unwrap();
    }
    let plan = world2.plan().await;
    assert!(
        plan.blockers
            .iter()
            .any(|b| b.contains("agent ciso cannot be archived")),
        "{:?}",
        plan.blockers
    );
}

#[tokio::test]
async fn ac6_an_offline_runtime_is_a_warning() {
    let world = World::new();
    world.live(|w| w.runtimes[0].online = false);
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert!(plan.warnings.iter().any(|w| w
        == "runtime \"Claude (m1)\" is offline; its agents will not run until the daemon is back"));
}

// ---- AC7 -------------------------------------------------------------------------------------

#[tokio::test]
#[allow(clippy::too_many_lines)] // one scenario with a change of every action and kind
async fn ac7_the_plan_text_has_every_action_and_every_kind_of_delete() {
    let world = World::synced().await;
    // Create: a new agent outside the team.
    // (the factory is rebuilt below with it)
    let mut d = draft();
    d.agents.push(agent_draft("ciso-2", "ciso"));
    d.agents[1].personality = Some("Calm.".into());
    let world2 = World::with(d);
    *world2.orchestrator.workspace.lock().unwrap() = world.live(|w| w.clone());
    *world2.orchestrator.resources.lock().unwrap() =
        world.orchestrator.resources.lock().unwrap().clone();
    let runtime_row = world2
        .state
        .insert_runtime(
            &world2.scope,
            NewRuntime {
                name: name("local"),
                kind: RuntimeKind::Host,
                remote_id: rid("01a24465-0000-7000-8000-000000000001"),
            },
        )
        .await
        .unwrap();
    let mut by_name = HashMap::new();
    for row in world.state.agents(&world.scope).await.unwrap() {
        let new = world2
            .state
            .insert_agent(
                &world2.scope,
                NewAgent {
                    name: row.name.clone(),
                    role: row.role,
                    provider: row.provider,
                    runtime: runtime_row.id.clone(),
                    remote_id: row.remote_id,
                },
            )
            .await
            .unwrap();
        by_name.insert(row.name, new);
    }
    // A tracked agent that left the factory: archive.
    world2.live(|w| {
        w.agents.push(LiveAgent {
            id: rid("agent-old"),
            name: "dev-old".into(),
            description: "d".into(),
            instructions: "i".into(),
            runtime_id: rid("rt-1"),
            model: None,
        });
        // Update: a drifted name and a runtime on another machine.
        let chief = w
            .agents
            .iter_mut()
            .find(|a| a.name == "chief-of-staff")
            .unwrap();
        chief.name = "Chief of Staff".into();
        chief.runtime_id = rid("rt-old");
        w.runtimes.push(runtime(
            "rt-old",
            "01a1fa16-0000-7000-8000-000000000009",
            "Claude (old-mini)",
            None,
            true,
        ));
        // Statuses: one is missing.
        w.statuses.retain(|s| s != "spec_ready");
        // Registry: one URL is missing, one was added by sync and is no longer wanted.
        w.registry.retain(|e| e.url != OTHER);
        w.registry.push(RegistryEntry {
            url: "https://github.com/fogondev/old".into(),
            raw: "{}".into(),
        });
        // Workflow: the todo step drifted.
        w.workflows[0].steps[1].instructions.push('!');
        // Project: a legacy project and a legacy repo.
        w.projects.push(LiveProject {
            id: rid("project-legacy"),
            title: "legacy".into(),
            workflow_id: None,
        });
    });
    world2
        .state
        .insert_agent(
            &world2.scope,
            NewAgent {
                name: name("dev-old"),
                role: Role::Developer,
                provider: Provider::ClaudeCode,
                runtime: runtime_row.id.clone(),
                remote_id: rid("agent-old"),
            },
        )
        .await
        .unwrap();
    world2
        .state
        .insert_project(
            &world2.scope,
            NewProject {
                name: name("legacy"),
                home_repo: "https://github.com/fogondev/legacy".into(),
                team: vec![],
                remote_id: rid("project-legacy"),
            },
        )
        .await
        .unwrap();
    world2
        .state
        .insert_registry_repo(
            &world2.scope,
            NewRegistryRepo {
                url: "https://github.com/fogondev/old".into(),
                added_at: DEC_1,
            },
        )
        .await
        .unwrap();
    // The project of the factory: a hand-attached repo and a missing one.
    let project_remote = world2
        .state
        .project(&world2.scope, &name("fogon"))
        .await
        .unwrap();
    assert!(
        project_remote.is_none(),
        "the fresh state has no project row yet"
    );
    // Track the project and its workflow, with the team the factory lists.
    let mut team = Vec::new();
    for member in &world2.factory.projects()[0].team {
        team.push(
            world2
                .state
                .agent(&world2.scope, member)
                .await
                .unwrap()
                .unwrap()
                .id,
        );
    }
    let project_row = world2
        .state
        .insert_project(
            &world2.scope,
            NewProject {
                name: name("fogon"),
                home_repo: FOGON.into(),
                team,
                remote_id: rid("project-fogon"),
            },
        )
        .await
        .unwrap();
    world2
        .state
        .insert_workflow(
            &world2.scope,
            NewWorkflow {
                project: project_row.id,
                remote_id: world2.live(|w| w.workflows[0].id.clone()),
            },
        )
        .await
        .unwrap();
    world2.orchestrator.resources.lock().unwrap().insert(
        "project-fogon".into(),
        vec![
            LiveResource {
                id: rid("resource-0"),
                url: FOGON.into(),
            },
            LiveResource {
                id: rid("resource-9"),
                url: "https://github.com/fogondev/legacy".into(),
            },
        ],
    );

    let plan = world2.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let text = plan.render();
    let expected = format!(
        "Orchestrator: multica.example.com, workspace fogon-dev

Statuses
  + create spec_ready                     missing from the workspace catalog
Agents
  ~ update chief-of-staff                 owned fields differ
      name: \"Chief of Staff\" → \"chief-of-staff\"
      runtime: \"Claude (old-mini)\" (daemon 01a1fa16-…) → \"Claude (m1)\" (daemon 01a24465-…)
  ~ update architect                      owned fields differ
      instructions: {old_len} bytes → {architect_len} bytes
  + create ciso-2                         new in factory.yaml
Workflows
  ~ update fogon                          rendered steps differ
      steps: todo (instructions)
Projects
  ~ update fogon                          repos differ
      repos: + {OTHER}
Registry repos
  + add {OTHER}  missing from the workspace registry

DELETES (need --confirm-deletes)
  - detach repo https://github.com/fogondev/legacy from project fogon  not in projects[].repos
  - archive project legacy                no longer in factory.yaml
  - archive agent dev-old                 no longer in factory.yaml
  - remove registry repo https://github.com/fogondev/old  (added by fogon sync on 2026-12-01)

Warnings
  ! agent ciso-2 will be created without a custom environment; set it with 'multica agent env'

Plan: 3 to create, 4 to update, 4 to delete.
Plan fingerprint: {fingerprint}
Apply it with: fogon sync --apply {fingerprint} --confirm-deletes
",
        old_len = "---\nid: architect\n---\n# Instructions for architect\n".len(),
        architect_len ="---\nid: architect\n---\n# Instructions for architect\n".len() + "\n\n## Personality (from factory.yaml)\n\nCalm.\n\n- Autonomy: medium\n- Verbosity: medium\n- Strictness: medium\n".len(),
        fingerprint = plan.fingerprint,
    );
    assert_eq!(text, expected);
    assert_eq!(plan.delete_count(), 4);
    assert!(plan.changes.iter().any(|c| c.action == PlanAction::Update));
}

#[tokio::test]
async fn ac7_text_from_multica_is_quoted() {
    let world = World::synced().await;
    world.live(|w| {
        w.agents[0].name = "evil\x1b[31m\nname".into();
        w.workflows.push(LiveWorkflow {
            id: rid("x"),
            name: "n".into(),
            description: String::new(),
            is_default: false,
            project_ids: vec![],
            steps: vec![],
        });
    });
    let plan = world.plan().await;
    let text = plan.render();
    assert!(!text.contains('\x1b'), "{text:?}");
    assert!(text.contains("\"evil\\u{1b}[31m\\u{a}name\""), "{text}");

    // And in a blocker: an unmanaged agent with a hostile name collides with a desired name.
    let world = World::new();
    world.live(|w| {
        w.agents.push(LiveAgent {
            id: rid("evil"),
            name: "architect".into(),
            description: String::new(),
            instructions: String::new(),
            runtime_id: rid("rt-1"),
            model: None,
        });
        w.runtimes[0].display_name = "Mine\x1b[2J".into();
        w.runtimes[0].online = false;
    });
    let plan = world.plan().await;
    let text = plan.render();
    assert!(!text.contains('\x1b'), "{text:?}");
    assert!(text.contains("Mine\\u{1b}[2J"), "{text}");
}

// ---- AC8 -------------------------------------------------------------------------------------

#[tokio::test]
async fn ac8_unmanaged_entities_are_never_touched() {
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
        w.workflows.push(LiveWorkflow {
            id: rid("u-wf"),
            name: "other flow".into(),
            description: String::new(),
            is_default: true,
            project_ids: vec![],
            steps: vec![],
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

// ---- AC24 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac24_the_custom_name_is_never_used_to_match() {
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
async fn ac24_a_bound_runtime_that_moves_to_another_daemon_is_a_blocker() {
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
    // Accepting it (what `adopt runtime` does) updates the agents' runtime.
    let row = world
        .state
        .runtime(&world.scope, &name("local"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        row.remote_id.as_str(),
        "01a24465-0000-7000-8000-000000000001"
    );
}

// ---- AC25 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac25_a_row_whose_id_is_not_in_the_snapshot_is_planned_as_a_create() {
    let world = World::synced().await;
    // The row of `architect` now holds the ID of an entity of another workspace.
    world.live(|w| w.agents.retain(|a| a.id.as_str() != "agent-8"));
    let before = world.state.agents(&world.scope).await.unwrap();
    assert!(before.iter().any(|a| a.remote_id.as_str() == "agent-8"));
    let plan = world.plan().await;
    let creates: Vec<_> = plan
        .changes
        .iter()
        .filter(|c| c.kind == EntityKind::Agent)
        .collect();
    assert_eq!(creates.len(), 1, "{:?}", kinds(&plan));
    assert_eq!(creates[0].action, PlanAction::Create);
    assert_eq!(
        creates[0].reason,
        "tracked agent agent-8 no longer exists in Multica"
    );
    assert!(creates[0].remote_id.is_none());
    // Nothing in the plan targets that ID.
    assert!(plan.changes.iter().all(|c| {
        c.remote_id
            .as_ref()
            .is_none_or(|id| id.as_str() != "agent-8")
    }));
    assert!(world.orchestrator.writes.lock().unwrap().is_empty());
}

// ---- AC26 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac26_urls_are_compared_after_normalization_and_path_case_is_kept() {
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
    let plan = world.plan().await;
    let got = kinds(&plan);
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

// ---- state tracking helpers --------------------------------------------------------------------

#[tokio::test]
async fn a_tracked_workflow_bound_to_other_projects_is_a_blocker() {
    let world = World::synced().await;
    world.live(|w| {
        w.projects.push(LiveProject {
            id: rid("sibling"),
            title: "sibling".into(),
            workflow_id: None,
        });
        w.workflows[0].project_ids.push(rid("sibling"));
    });
    let plan = world.plan().await;
    assert_eq!(plan.blockers.len(), 1);
    assert!(
        plan.blockers[0].contains("is bound to other projects too"),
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

// ---- D77: no `qa` step -----------------------------------------------------------------------

/// AC41: an issue still in `qa` blocks the plan, names the issue and the status, and the plan
/// changes nothing (apply refuses a plan with blockers).
#[tokio::test]
async fn ac41_an_issue_still_in_qa_is_a_blocker_and_nothing_is_written() {
    let world = World::synced().await;
    world.live(|w| {
        w.retired_status_issues
            .push(("FOGO-77".to_owned(), "qa".to_owned()));
    });
    let plan = world.plan().await;
    assert_eq!(plan.blockers.len(), 1, "{:?}", plan.blockers);
    assert!(plan.blockers[0].contains("FOGO-77"), "{:?}", plan.blockers);
    assert!(
        plan.blockers[0].contains("issues in qa finish under the old flow first"),
        "{:?}",
        plan.blockers
    );
    assert!(world.orchestrator.writes.lock().unwrap().is_empty());

    world.live(|w| w.retired_status_issues.clear());
    let plan = world.plan().await;
    assert_eq!(plan.blockers.len(), 0, "{:?}", plan.blockers);
}

fn model_changes(plan: &SyncPlan) -> Vec<(String, String)> {
    plan.changes
        .iter()
        .filter(|c| c.kind == EntityKind::Agent)
        .flat_map(|c| {
            c.fields
                .iter()
                .filter(|f| f.name == "model")
                .map(|f| (c.subject.clone(), f.detail.clone()))
        })
        .collect()
}

#[tokio::test]
async fn a_model_that_matches_the_role_is_no_change() {
    let world = World::synced().await;
    let plan = world.plan().await;
    assert!(plan.changes.iter().all(|c| c.kind != EntityKind::Agent));
}

#[tokio::test]
async fn a_model_that_differs_from_the_role_is_an_agent_update() {
    for live in [None, Some("sonnet".to_owned())] {
        let world = World::synced().await;
        world.live(|w| {
            let architect = w.agents.iter_mut().find(|a| a.name == "architect").unwrap();
            architect.model.clone_from(&live);
        });
        let plan = world.plan().await;
        let old = live.map_or("none".to_owned(), |m| format!("\"{m}\""));
        assert_eq!(
            model_changes(&plan),
            [("architect".to_owned(), format!("{old} → \"opus\""))]
        );
    }
}

#[tokio::test]
async fn a_role_without_a_model_leaves_the_model_set_by_hand() {
    let world = World::synced().await;
    world.live(|w| {
        let developer = w.agents.iter_mut().find(|a| a.name == "developer").unwrap();
        developer.model = Some("opus".into());
    });
    let plan = world.plan().await;
    assert!(plan.changes.iter().all(|c| c.kind != EntityKind::Agent));
}
