//! `apply_sync`, `adopt` and `forget` through their ports, with fakes (AC14–AC20, AC24).

#![allow(clippy::unwrap_used, clippy::expect_used)]
// test code may panic
// Test-only style lints: failure messages print the value anyway, the numbers are tiny, and a
// scenario test reads best as one function.
#![allow(
    clippy::assert_is_empty,
    clippy::cast_possible_truncation,
    clippy::too_many_lines
)]

use super::plan_tests::{DEC_1, FOGON, OTHER, Source, World, draft, name, rid, runtime};
use super::test_support::FakePack;
use super::*;
use crate::factory::domain::{ChangeAction, EntityKind, FactoryDraft, SyncOutcome, Timestamp};

struct FixedClock;

impl Clock for FixedClock {
    fn now(&self) -> Timestamp {
        Timestamp(DEC_1.0 + 60_000)
    }
}

fn ctx(world: &World) -> SyncContext<'_> {
    SyncContext {
        factory: &world.factory,
        pack: &FakePack,
        state: &world.state,
        orchestrator: &world.orchestrator,
        destination: "multica.example.com",
        scope: &world.scope,
    }
}

async fn apply(world: &World, fingerprint: &str, confirm: bool) -> Result<ApplyReport, SyncError> {
    apply_sync(&ctx(world), fingerprint, confirm, &FixedClock).await
}

/// Plans and applies, expecting everything to work.
async fn sync(world: &World, confirm: bool) -> ApplyReport {
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let report = apply(world, &plan.fingerprint, confirm).await.unwrap();
    assert_eq!(report.failure, None);
    report
}

fn writes(world: &World) -> Vec<String> {
    world.orchestrator.writes.lock().unwrap().clone()
}

fn reload(world: &mut World, change: impl FnOnce(&mut FactoryDraft)) {
    let mut edited = draft();
    change(&mut edited);
    world.factory = load_factory(&Source(edited), &super::plan_tests::Env).unwrap();
}

async fn runs(world: &World) -> Vec<crate::factory::domain::SyncRun> {
    world.state.sync_runs(&world.scope, 10).await.unwrap()
}

// ---- AC14 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac14_apply_creates_everything_and_a_second_sync_has_nothing_to_do() {
    let world = World::new();
    let plan = world.plan().await;
    let report = sync(&world, false).await;

    assert_eq!(report.outcome, SyncOutcome::Succeeded);
    let applied: Vec<(ChangeAction, EntityKind, String)> = report
        .changes
        .iter()
        .map(|c| (c.action, c.kind, c.subject.clone()))
        .collect();
    let planned: Vec<(ChangeAction, EntityKind, String)> = plan
        .changes
        .iter()
        .map(|c| (ChangeAction::Created, c.kind, c.subject.clone()))
        .collect();
    assert_eq!(applied, planned, "every change, in plan order");

    let scope = &world.scope;
    assert_eq!(world.state.agents(scope).await.unwrap().len(), 5);
    let projects = world.state.projects(scope).await.unwrap();
    assert_eq!(projects.len(), 1);
    assert_eq!(projects[0].team.len(), 5);
    assert_eq!(world.state.workflows(scope).await.unwrap().len(), 1);
    assert_eq!(world.state.registry_repos(scope).await.unwrap().len(), 3);
    assert_eq!(world.state.runtimes(scope).await.unwrap().len(), 1);
    let recorded = runs(&world).await;
    assert_eq!(recorded.len(), 1);
    assert_eq!(recorded[0].outcome, SyncOutcome::Succeeded);
    assert_eq!(recorded[0].changes, report.changes);
    assert_eq!(recorded[0].started_at, FixedClock.now());

    let again = world.plan().await;
    assert!(again.changes.is_empty(), "{:?}", again.changes);
    assert!(
        again
            .render()
            .contains("No changes. Multica matches factory.yaml.")
    );
    let writes_before = writes(&world).len();
    let nothing = apply(&world, &again.fingerprint, false).await.unwrap();
    assert!(nothing.changes.is_empty());
    assert_eq!(writes(&world).len(), writes_before);
    assert_eq!(
        runs(&world).await.len(),
        1,
        "an empty apply records nothing"
    );
}

#[tokio::test]
async fn the_workflow_is_created_with_the_ids_of_this_run() {
    let world = World::new();
    sync(&world, false).await;
    let live = world.orchestrator.workspace.lock().unwrap().clone();
    let workflow = &live.workflows[0];
    let handlers: Vec<_> = workflow
        .steps
        .iter()
        .filter_map(|s| s.handler.clone())
        .collect();
    assert_eq!(handlers.len(), 5);
    for handler in handlers {
        assert!(live.agents.iter().any(|a| a.id == handler));
    }
    assert_eq!(live.projects[0].workflow_id.as_ref(), Some(&workflow.id));
}

// ---- AC15 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac15_a_plan_that_changed_is_refused_without_writes() {
    let mut world = World::new();
    let plan = world.plan().await;

    let wrong = apply(&world, "0000000000000000", false).await;
    assert!(matches!(wrong, Err(SyncError::FingerprintMismatch { .. })));
    assert!(
        wrong
            .unwrap_err()
            .to_string()
            .contains("another Fogón version")
    );

    reload(&mut world, |d| d.projects[0].repos.truncate(1));
    let moved = apply(&world, &plan.fingerprint, false).await;
    assert!(matches!(moved, Err(SyncError::FingerprintMismatch { .. })));
    assert!(writes(&world).is_empty());
    assert!(runs(&world).await.is_empty());
}

#[tokio::test]
async fn a_blocked_plan_is_never_applied() {
    let world = World::new();
    world.live(|w| w.runtimes.clear());
    let plan = world.plan().await;
    assert!(!plan.blockers.is_empty());
    let result = apply(&world, &plan.fingerprint, true).await;
    assert!(matches!(result, Err(SyncError::Blocked(_))));
    assert!(writes(&world).is_empty());
}

// ---- AC16 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac16_a_repo_detach_alone_needs_confirm_deletes() {
    let world = World::new();
    sync(&world, false).await;
    let project = world.live(|w| w.projects[0].id.clone());
    world
        .orchestrator
        .resources
        .lock()
        .unwrap()
        .entry(project.to_string())
        .or_default()
        .push(LiveResource {
            id: rid("res-legacy"),
            url: "https://github.com/fogondev/legacy".into(),
        });
    let plan = world.plan().await;
    assert_eq!(plan.delete_count(), 1);
    let writes_before = writes(&world).len();

    let refused = apply(&world, &plan.fingerprint, false).await;
    assert_eq!(refused, Err(SyncError::DeletesNotConfirmed(1)));
    assert_eq!(writes(&world).len(), writes_before);

    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(report.failure, None);
    assert_eq!(
        writes(&world).last().unwrap(),
        &format!("remove_project_resource {project}")
    );
    assert!(world.plan().await.changes.is_empty());
}

#[tokio::test]
async fn ac16_deletes_archive_and_remove_rows_after_every_create_and_update() {
    let mut with_extra = draft();
    with_extra
        .agents
        .push(super::plan_tests::agent_draft("extra-dev", "developer"));
    let mut world = World::with(with_extra);
    sync(&world, false).await;
    assert_eq!(world.state.agents(&world.scope).await.unwrap().len(), 6);

    reload(&mut world, |d| {
        d.projects[0].repos.truncate(1);
        d.agents[0].display_name = Some("Chief".into());
    });
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert_eq!(
        plan.delete_count(),
        3,
        "archive, detach and registry removal"
    );
    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(report.failure, None);

    let log = writes(&world);
    let position = |prefix: &str| log.iter().rposition(|w| w.starts_with(prefix)).unwrap();
    assert!(position("update_agent") < position("remove_project_resource"));
    assert!(position("remove_project_resource") < position("archive_agent"));
    assert!(position("archive_agent") < position("set_registry"));
    assert_eq!(world.state.agents(&world.scope).await.unwrap().len(), 5);
    assert_eq!(
        world
            .state
            .registry_repos(&world.scope)
            .await
            .unwrap()
            .len(),
        2
    );
    let live = world.orchestrator.workspace.lock().unwrap().clone();
    assert_eq!(live.agents.len(), 5, "archived, not listed any more");
    assert_eq!(live.registry.len(), 2);
    assert!(world.plan().await.changes.is_empty());
}

#[tokio::test]
async fn ac16_a_project_that_left_the_file_is_archived_never_deleted() {
    let mut world = World::new();
    sync(&world, false).await;
    reload(&mut world, |d| d.projects.clear());
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert_eq!(
        apply(&world, &plan.fingerprint, false).await,
        Err(SyncError::DeletesNotConfirmed(plan.delete_count()))
    );
    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(report.failure, None);
    let log = writes(&world);
    assert!(log.iter().any(|w| w.starts_with("archive_project")));
    assert!(!log.iter().any(|w| w.starts_with("delete")));
    assert!(world.state.projects(&world.scope).await.unwrap().is_empty());
    assert!(
        world
            .state
            .workflows(&world.scope)
            .await
            .unwrap()
            .is_empty()
    );
    // Only the memory repository is still wanted.
    assert_eq!(
        world
            .state
            .registry_repos(&world.scope)
            .await
            .unwrap()
            .len(),
        1
    );
}

// ---- team changes ----------------------------------------------------------------------------

async fn team_names(world: &World, project: &str) -> Vec<String> {
    let row = world
        .state
        .project(&world.scope, &name(project))
        .await
        .unwrap()
        .unwrap();
    let agents = world.state.agents(&world.scope).await.unwrap();
    row.team
        .iter()
        .map(|id| {
            agents
                .iter()
                .find(|a| &a.id == id)
                .unwrap()
                .name
                .to_string()
        })
        .collect()
}

#[tokio::test]
async fn a_team_change_is_planned_and_applied_before_the_agents_leave() {
    let mut world = World::new();
    sync(&world, false).await;
    reload(&mut world, |d| {
        d.agents.retain(|a| a.name != "ciso");
        d.agents
            .push(super::plan_tests::agent_draft("ciso-2", "ciso"));
        d.projects[0].team = [
            "developer",
            "chief-of-staff",
            "architect",
            "devops",
            "ciso-2",
        ]
        .map(String::from)
        .to_vec();
    });
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let project = plan
        .changes
        .iter()
        .find(|c| c.kind == EntityKind::Project)
        .expect("the team change is in the plan");
    let team = project.fields.iter().find(|f| f.name == "team").unwrap();
    assert_eq!(team.detail, "+ ciso-2, - ciso");
    assert!(plan.render().contains("team: + ciso-2, - ciso"));

    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(report.failure, None);
    assert_eq!(
        team_names(&world, "fogon").await,
        [
            "developer",
            "chief-of-staff",
            "architect",
            "devops",
            "ciso-2"
        ]
    );
    assert!(world.plan().await.changes.is_empty());
}

#[tokio::test]
async fn a_reordered_team_is_a_change() {
    let mut world = World::new();
    sync(&world, false).await;
    reload(&mut world, |d| {
        d.projects[0].team.reverse();
    });
    let plan = world.plan().await;
    let project = plan
        .changes
        .iter()
        .find(|c| c.kind == EntityKind::Project)
        .unwrap();
    assert_eq!(project.fields[0].detail, "reordered");
    assert_eq!(
        apply(&world, &plan.fingerprint, false)
            .await
            .unwrap()
            .failure,
        None
    );
    assert_eq!(team_names(&world, "fogon").await[0], "ciso");
}

#[tokio::test]
async fn an_agent_archived_in_multica_but_still_in_the_state_is_removed_from_it() {
    let mut world = World::new();
    sync(&world, false).await;
    let old = world
        .state
        .agent(&world.scope, &name("ciso"))
        .await
        .unwrap()
        .unwrap();
    // Left over from a sync that stopped after the remote archive.
    world.live(|w| w.agents.retain(|a| a.id != old.remote_id));
    reload(&mut world, |d| {
        d.agents.retain(|a| a.name != "ciso");
        d.agents
            .push(super::plan_tests::agent_draft("ciso-2", "ciso"));
        for member in &mut d.projects[0].team {
            if member == "ciso" {
                *member = "ciso-2".into();
            }
        }
    });
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert!(
        plan.changes
            .iter()
            .any(|c| c.action == super::plan::PlanAction::Delete && c.subject == "ciso")
    );
    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(report.failure, None);
    assert!(
        world
            .state
            .agent(&world.scope, &name("ciso"))
            .await
            .unwrap()
            .is_none()
    );
    // Multica answers 409 to archiving an archived agent: nothing is sent for it.
    assert!(
        !writes(&world)
            .iter()
            .any(|w| w.contains(old.remote_id.as_str()) && w.starts_with("archive_agent")),
        "{:?}",
        writes(&world)
    );
    assert!(world.plan().await.changes.is_empty());
}

// ---- AC17 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac17_a_failure_halfway_leaves_the_state_consistent_and_the_next_run_continues() {
    let world = World::new();
    // Writes: 4 statuses, the registry, then one per agent: fail the third agent.
    *world.orchestrator.fail_write.lock().unwrap() = Some(8);
    let plan = world.plan().await;
    let report = apply(&world, &plan.fingerprint, false).await.unwrap();

    assert_eq!(report.outcome, SyncOutcome::Partial);
    assert!(matches!(report.failure, Some(SyncError::Orchestrator(_))));
    assert_eq!(report.changes.len(), 4 + 3 + 2);
    assert_eq!(world.state.agents(&world.scope).await.unwrap().len(), 2);
    let recorded = runs(&world).await;
    assert_eq!(recorded[0].outcome, SyncOutcome::Partial);
    assert_eq!(recorded[0].changes.len(), 9);

    *world.orchestrator.fail_write.lock().unwrap() = None;
    let rest = world.plan().await;
    assert!(rest.blockers.is_empty(), "{:?}", rest.blockers);
    let remaining: Vec<&str> = rest.changes.iter().map(|c| c.subject.as_str()).collect();
    assert_eq!(remaining, ["developer", "devops", "ciso", "fogon", "fogon"]);
    let done = apply(&world, &rest.fingerprint, false).await.unwrap();
    assert_eq!(done.outcome, SyncOutcome::Succeeded);
    assert!(world.plan().await.changes.is_empty());
}

#[tokio::test]
async fn ac17_a_failure_before_any_change_is_a_failed_run() {
    let world = World::new();
    *world.orchestrator.fail_write.lock().unwrap() = Some(1);
    let plan = world.plan().await;
    let report = apply(&world, &plan.fingerprint, false).await.unwrap();
    assert_eq!(report.outcome, SyncOutcome::Failed);
    assert!(report.changes.is_empty());
    assert_eq!(runs(&world).await[0].outcome, SyncOutcome::Failed);
    let text = report.render();
    assert!(text.contains("Applied 0 changes (failed)."), "{text}");
}

#[tokio::test]
async fn ac17_a_crash_after_a_remote_create_never_leads_to_a_second_create() {
    let world = World::new();
    // The agent exists in Multica, but the state never heard of it.
    world.live(|w| {
        w.agents.push(LiveAgent {
            id: rid("lost-agent"),
            name: "chief-of-staff".into(),
            description: String::new(),
            instructions: String::new(),
            runtime_id: rid("rt-1"),
            model: None,
        });
    });
    let plan = world.plan().await;
    assert!(
        plan.blockers.iter().any(|b| b.contains("adopt")),
        "{:?}",
        plan.blockers
    );
    assert!(matches!(
        apply(&world, &plan.fingerprint, true).await,
        Err(SyncError::Blocked(_))
    ));
    assert!(writes(&world).is_empty());
}

// ---- AC20 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac20_a_tracked_entity_missing_from_multica_is_created_again() {
    let world = World::new();
    sync(&world, false).await;
    let old = world
        .state
        .agent(&world.scope, &name("architect"))
        .await
        .unwrap()
        .unwrap();
    world.live(|w| w.agents.retain(|a| a.id != old.remote_id));

    let plan = world.plan().await;
    assert!(
        plan.changes
            .iter()
            .any(|c| c.reason.contains("no longer exists in Multica"))
    );
    let report = apply(&world, &plan.fingerprint, false).await.unwrap();
    assert_eq!(report.failure, None);
    let row = world
        .state
        .agent(&world.scope, &name("architect"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.id, old.id, "the row is kept");
    assert_ne!(row.remote_id, old.remote_id, "its remote ID is replaced");
    assert!(world.plan().await.changes.is_empty());
}

#[tokio::test]
async fn ac20_an_archive_that_gets_404_is_done_and_an_update_that_gets_404_stops() {
    let mut world = World::new();
    sync(&world, false).await;
    reload(&mut world, |d| {
        d.projects.clear();
    });
    let project = world
        .state
        .project(&world.scope, &name("fogon"))
        .await
        .unwrap()
        .unwrap();
    world
        .orchestrator
        .gone
        .lock()
        .unwrap()
        .push(project.remote_id.to_string());
    let plan = world.plan().await;
    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(
        report.failure, None,
        "404 on an archive means it is already gone"
    );
    assert!(world.state.projects(&world.scope).await.unwrap().is_empty());

    let world = World::new();
    sync(&world, false).await;
    let agent = world
        .state
        .agent(&world.scope, &name("devops"))
        .await
        .unwrap()
        .unwrap();
    world.live(|w| {
        w.agents
            .iter_mut()
            .find(|a| a.id == agent.remote_id)
            .unwrap()
            .name = "Old".into();
    });
    world
        .orchestrator
        .gone
        .lock()
        .unwrap()
        .push(agent.remote_id.to_string());
    let plan = world.plan().await;
    let report = apply(&world, &plan.fingerprint, false).await.unwrap();
    assert_eq!(
        report.failure,
        Some(SyncError::Orchestrator(OrchestratorError::NotFound))
    );
    assert_eq!(report.outcome, SyncOutcome::Failed);
}

// ---- adoption (AC18, AC24) -------------------------------------------------------------------

fn uuid(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012}")
}

const ROLES: [&str; 5] = ["chief-of-staff", "architect", "developer", "devops", "ciso"];

/// A workspace made by hand: five agents with their own names, the project `fogon` with its own
/// workflow, and a second project that shares the agents.
fn handmade(world: &World) {
    world.live(|w| {
        w.statuses = [
            "backlog",
            "todo",
            "spec_ready",
            "in_dev",
            "integration",
            "security_review",
            "done",
            "blocked",
            "cancelled",
        ]
        .map(String::from)
        .to_vec();
        w.registry = [FOGON, OTHER, "https://github.com/fogondev/brigade-memory"]
            .map(|url| RegistryEntry {
                url: url.into(),
                raw: format!("{{\"url\":\"{url}\"}}"),
            })
            .to_vec();
        for (i, role) in ROLES.iter().enumerate() {
            w.agents.push(LiveAgent {
                id: rid(&uuid(10 + i as u32)),
                name: format!("Hand made {role}"),
                description: "by hand".into(),
                instructions: "by hand".into(),
                runtime_id: rid("rt-1"),
                model: None,
            });
        }
        let handler = |i: usize| Some(rid(&uuid(10 + i as u32)));
        let steps = || {
            vec![WorkflowStep {
                status_key: "todo".into(),
                handler: handler(0),
                instructions: "by hand".into(),
                next_status_key: None,
                back_status_key: None,
            }]
        };
        w.workflows = vec![
            LiveWorkflow {
                id: rid(&uuid(20)),
                name: "Fogón brigade (fogon)".into(),
                description: "by hand".into(),
                is_default: false,
                project_ids: vec![rid(&uuid(30))],
                steps: steps(),
            },
            LiveWorkflow {
                id: rid(&uuid(21)),
                name: "Fogón brigade (fogon.dev)".into(),
                description: "by hand".into(),
                is_default: false,
                project_ids: vec![rid(&uuid(31))],
                steps: steps(),
            },
        ];
        w.projects = vec![
            LiveProject {
                id: rid(&uuid(30)),
                title: "fogon".into(),
                workflow_id: Some(rid(&uuid(20))),
            },
            LiveProject {
                id: rid(&uuid(31)),
                title: "fogon.dev".into(),
                workflow_id: Some(rid(&uuid(21))),
            },
        ];
    });
    let resources = [FOGON, OTHER]
        .iter()
        .enumerate()
        .map(|(i, url)| LiveResource {
            id: rid(&uuid(40 + i as u32)),
            url: (*url).into(),
        })
        .collect();
    world
        .orchestrator
        .resources
        .lock()
        .unwrap()
        .insert(uuid(30), resources);
}

async fn adopt_text(
    world: &World,
    kind: &str,
    subject: &str,
    id: &str,
) -> Result<String, SyncError> {
    let target = AdoptTarget::parse(kind, subject, id)?;
    adopt(&ctx(world), &target, &FixedClock).await
}

async fn adopt_brigade(world: &World) {
    for (i, role) in ROLES.iter().enumerate() {
        adopt_text(world, "agent", role, &uuid(10 + i as u32))
            .await
            .unwrap();
    }
    let text = adopt_text(world, "project", "fogon", &uuid(30))
        .await
        .unwrap();
    assert!(text.contains("and its workflow"), "{text}");
}

#[tokio::test]
async fn ac18_adopting_the_handmade_brigade_writes_nothing_and_shows_only_updates() {
    let world = World::new();
    handmade(&world);
    adopt_brigade(&world).await;

    assert!(writes(&world).is_empty(), "adopt never writes to Multica");
    assert_eq!(world.state.workflows(&world.scope).await.unwrap().len(), 1);
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert!(!plan.changes.is_empty());
    assert!(
        plan.changes.iter().all(|c| c.action == PlanAction::Update),
        "{:?}",
        plan.changes
    );
    let touched: Vec<&str> = plan.changes.iter().map(|c| c.subject.as_str()).collect();
    assert!(
        !touched.contains(&"fogon.dev"),
        "the unmanaged project is left alone"
    );
    let recorded = runs(&world).await;
    assert!(
        recorded
            .iter()
            .all(|r| r.changes[0].action == ChangeAction::Adopted)
    );

    let report = apply(&world, &plan.fingerprint, false).await.unwrap();
    assert_eq!(report.failure, None);
    assert!(world.plan().await.changes.is_empty());
}

#[tokio::test]
async fn ac18_a_hand_attached_resource_is_a_delete_that_needs_the_flag() {
    let world = World::new();
    handmade(&world);
    world
        .orchestrator
        .resources
        .lock()
        .unwrap()
        .get_mut(&uuid(30))
        .unwrap()
        .push(LiveResource {
            id: rid(&uuid(49)),
            url: "https://github.com/fogondev/hand-attached".into(),
        });
    adopt_brigade(&world).await;
    let plan = world.plan().await;
    assert_eq!(plan.delete_count(), 1);
    assert_eq!(
        apply(&world, &plan.fingerprint, false).await,
        Err(SyncError::DeletesNotConfirmed(1))
    );
    assert!(writes(&world).is_empty());
}

#[tokio::test]
async fn ac18_forget_project_removes_its_rows_and_nothing_else() {
    let world = World::new();
    handmade(&world);
    adopt_brigade(&world).await;
    let target = ForgetTarget::parse("project", "fogon").unwrap();
    let text = forget(&ctx(&world), &target, &FixedClock).await.unwrap();
    assert!(text.contains("forgot project fogon"));
    assert!(world.state.projects(&world.scope).await.unwrap().is_empty());
    assert!(
        world
            .state
            .workflows(&world.scope)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(world.state.agents(&world.scope).await.unwrap().len(), 5);
    assert!(writes(&world).is_empty());
    let last = runs(&world).await;
    assert!(
        last[0]
            .changes
            .iter()
            .all(|c| c.action == ChangeAction::Forgotten)
    );
}

#[tokio::test]
async fn ac18_an_agent_of_a_tracked_project_cannot_be_forgotten() {
    let world = World::new();
    handmade(&world);
    adopt_brigade(&world).await;
    let target = ForgetTarget::parse("agent", "developer").unwrap();
    let result = forget(&ctx(&world), &target, &FixedClock).await;
    assert!(matches!(
        result,
        Err(SyncError::State(StateError::InUse { .. }))
    ));
    assert_eq!(world.state.agents(&world.scope).await.unwrap().len(), 5);
}

#[tokio::test]
async fn ac18_adopt_refuses_what_it_should_without_writing() {
    let world = World::new();
    handmade(&world);
    let chief = uuid(10);
    let cases: [(&str, &str, String); 5] = [
        ("agent", "nobody", chief.clone()),
        ("agent", "architect", uuid(999)),
        ("project", "fogon", uuid(30)),
        ("workflow", "fogon", uuid(20)),
        ("runtime", "local", uuid(77)),
    ];
    for (kind, subject, id) in cases {
        let result = adopt_text(&world, kind, subject, &id).await;
        assert!(
            matches!(result, Err(SyncError::Adopt(_))),
            "{kind} {subject}: {result:?}"
        );
    }
    // Adopting works once, and the same ID or name cannot be adopted twice.
    adopt_text(&world, "agent", "chief-of-staff", &chief)
        .await
        .unwrap();
    for (subject, id) in [("chief-of-staff", chief.clone()), ("architect", chief)] {
        let again = adopt_text(&world, "agent", subject, &id).await;
        assert!(matches!(again, Err(SyncError::Adopt(_))), "{again:?}");
    }
    assert_eq!(world.state.agents(&world.scope).await.unwrap().len(), 1);
    assert!(writes(&world).is_empty());
}

#[tokio::test]
async fn ac18_arguments_are_validated_before_anything_is_read() {
    let bad_id = AdoptTarget::parse("agent", "architect", "not-a-uuid");
    assert!(matches!(bad_id, Err(SyncError::Adopt(_))));
    let bad_name = AdoptTarget::parse("agent", "Not A Name", &uuid(1));
    assert!(matches!(bad_name, Err(SyncError::Adopt(_))));
    let bad_kind = AdoptTarget::parse("squad", "architect", &uuid(1));
    assert!(matches!(bad_kind, Err(SyncError::Adopt(_))));
    assert!(matches!(
        ForgetTarget::parse("repo", "http://x.dev/a"),
        Err(SyncError::Adopt(_))
    ));
    assert!(matches!(
        ForgetTarget::parse("repo", "ssh://x.dev/a"),
        Err(SyncError::Adopt(_))
    ));
    assert!(matches!(
        ForgetTarget::parse("squad", "a"),
        Err(SyncError::Adopt(_))
    ));
    assert!(matches!(
        ForgetTarget::parse("agent", "A"),
        Err(SyncError::Adopt(_))
    ));
    assert!(ForgetTarget::parse("repo", FOGON).is_ok());
}

#[tokio::test]
async fn adopting_a_workflow_and_forgetting_things() {
    let world = World::new();
    handmade(&world);
    // The project is adopted with a workflow it shares: none is adopted automatically.
    world.live(|w| w.workflows[0].project_ids.push(rid(&uuid(31))));
    for (i, role) in ROLES.iter().enumerate() {
        adopt_text(&world, "agent", role, &uuid(10 + i as u32))
            .await
            .unwrap();
    }
    let text = adopt_text(&world, "project", "fogon", &uuid(30))
        .await
        .unwrap();
    assert!(text.contains("no workflow was adopted"), "{text}");
    let text = adopt_text(&world, "workflow", "fogon", &uuid(20))
        .await
        .unwrap();
    assert!(text.contains("adopted workflow"), "{text}");
    assert!(
        adopt_text(&world, "workflow", "fogon", &uuid(21))
            .await
            .is_err()
    );

    let forget_workflow = ForgetTarget::parse("workflow", "fogon").unwrap();
    forget(&ctx(&world), &forget_workflow, &FixedClock)
        .await
        .unwrap();
    assert!(
        forget(&ctx(&world), &forget_workflow, &FixedClock)
            .await
            .is_err()
    );

    let repo = ForgetTarget::parse("repo", FOGON).unwrap();
    assert!(
        forget(&ctx(&world), &repo, &FixedClock).await.is_err(),
        "not added by sync"
    );
    let sync_world = World::new();
    sync(&sync_world, false).await;
    let text = forget(&ctx(&sync_world), &repo, &FixedClock).await.unwrap();
    assert!(text.contains("forgot registry repo"));
    assert_eq!(
        sync_world
            .state
            .registry_repos(&sync_world.scope)
            .await
            .unwrap()
            .len(),
        2
    );
}

// ---- AC24 ------------------------------------------------------------------------------------

#[tokio::test]
async fn ac24_a_runtime_that_moves_needs_adopt_runtime() {
    let world = World::new();
    sync(&world, false).await;
    let d2 = uuid(500);
    world.live(|w| {
        w.runtimes = vec![runtime(
            "rt-2",
            &d2,
            "Claude (m1)",
            Some("Claude (new box)"),
            true,
        )];
    });
    let blocked = world.plan().await;
    assert!(
        blocked
            .blockers
            .iter()
            .any(|b| b.contains("01a24465") && b.contains(&d2)),
        "{:?}",
        blocked.blockers
    );

    // A daemon of no local runtime of this machine is refused and nothing changes.
    let refused = adopt_text(&world, "runtime", "local", &uuid(501)).await;
    assert!(matches!(refused, Err(SyncError::Adopt(_))));
    assert!(!world.plan().await.blockers.is_empty());

    let text = adopt_text(&world, "runtime", "local", &d2).await.unwrap();
    assert!(
        text.contains("→") && text.contains("Claude (new box)"),
        "{text}"
    );
    let plan = world.plan().await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    assert_eq!(plan.changes.len(), 5);
    assert!(
        plan.changes
            .iter()
            .all(|c| c.fields.iter().any(|f| f.name == "runtime"))
    );
    let report = apply(&world, &plan.fingerprint, false).await.unwrap();
    assert_eq!(report.failure, None);
    assert!(world.plan().await.changes.is_empty());
}

// ---- registry removal only touches what sync added (CISO B1) ---------------------------------

#[tokio::test]
async fn b1_a_variant_someone_else_added_is_never_planned_for_removal() {
    let mut world = World::new();
    sync(&world, false).await;
    // Someone added `…/other.git` by hand; the URL sync added (`…/other`) is gone.
    world.live(|w| {
        w.registry.retain(|e| e.url != OTHER);
        w.registry.push(RegistryEntry {
            url: format!("{OTHER}.git"),
            raw: format!("{{\"url\":\"{OTHER}.git\"}}"),
        });
    });
    reload(&mut world, |d| d.projects[0].repos.truncate(1));
    let plan = world.plan().await;
    assert!(
        plan.changes
            .iter()
            .all(|c| !matches!(c.data, ChangeData::RegistryRemove { .. })),
        "{:?}",
        plan.changes
    );
}

#[tokio::test]
async fn b1_removal_drops_only_the_entry_that_is_byte_equal() {
    let mut world = World::new();
    sync(&world, false).await;
    world.live(|w| {
        w.registry.push(RegistryEntry {
            url: format!("{OTHER}.git"),
            raw: format!("{{\"url\":\"{OTHER}.git\",\"keep\":true}}"),
        });
    });
    reload(&mut world, |d| d.projects[0].repos.truncate(1));
    let plan = world.plan().await;
    let report = apply(&world, &plan.fingerprint, true).await.unwrap();
    assert_eq!(report.failure, None);
    let urls: Vec<String> = world.live(|w| w.registry.iter().map(|e| e.url.clone()).collect());
    assert!(urls.contains(&format!("{OTHER}.git")), "{urls:?}");
    assert!(!urls.contains(&OTHER.to_owned()), "{urls:?}");
}
