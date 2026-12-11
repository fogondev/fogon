//! `fogon sync` as "apply the configuration": the plan, its fingerprint and the apply, against a
//! fake orchestrator that keeps projects in memory.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::factory::domain::{
    AgentProfileDraft, Factory, FactoryDraft, LimitsDraft, ProjectDraft, RepoDraft,
};
use crate::work::application::WorkError;
use crate::work::domain::Project as WorkProject;

struct NoVars;

impl Environment for NoVars {
    fn var(&self, _: &str) -> Option<String> {
        None
    }
}

struct Source(FactoryDraft);

impl FactorySource for Source {
    fn load(&self) -> Result<FactoryDraft, FactorySourceError> {
        Ok(self.0.clone())
    }
}

struct NoSkills;

impl SkillPack for NoSkills {
    fn skills(&self) -> Result<Vec<Skill>, SkillError> {
        Ok(Vec::new())
    }
}

/// The projects of an orchestrator, in memory; `fail_on` makes the write of that project fail.
#[derive(Default)]
struct Fake {
    projects: Mutex<Vec<WorkProject>>,
    fail_on: Mutex<Option<String>>,
    writes: Mutex<Vec<String>>,
    /// Projects that already have tickets.
    with_tickets: Mutex<Vec<String>>,
}

#[async_trait]
impl ConfigTarget for Fake {
    async fn projects(&self) -> Result<Vec<WorkProject>, WorkError> {
        Ok(self.projects.lock().unwrap().clone())
    }

    async fn apply_project(&self, project: WorkProject) -> Result<(), WorkError> {
        if self.fail_on.lock().unwrap().as_deref() == Some(project.name.as_str()) {
            return Err(WorkError::Unavailable("down".to_owned()));
        }
        self.writes.lock().unwrap().push(project.name.clone());
        let mut projects = self.projects.lock().unwrap();
        projects.retain(|existing| existing.name != project.name);
        projects.push(project);
        Ok(())
    }

    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError> {
        Ok(self
            .with_tickets
            .lock()
            .unwrap()
            .iter()
            .any(|p| p == project))
    }
}

fn project(name: &str, repo: &str) -> ProjectDraft {
    ProjectDraft {
        name: name.into(),
        repos: vec![RepoDraft {
            url: repo.into(),
            home: Some(true),
        }],
        agent_profile: Some("default".into()),
        done_criteria: vec!["CI is green".into()],
        ..ProjectDraft::default()
    }
}

fn draft() -> FactoryDraft {
    FactoryDraft {
        providers: vec!["claude-code".into()],
        agent_profiles: vec![AgentProfileDraft {
            name: "default".into(),
            provider: "claude-code".into(),
            model: Some("opus".into()),
            effort: Some("high".into()),
            limits: Some(LimitsDraft {
                tokens: Some(400_000),
                minutes: Some(60),
            }),
            ..AgentProfileDraft::default()
        }],
        projects: vec![
            project("fogon", "https://github.com/fogondev/fogon"),
            project("web", "https://github.com/acme/web"),
        ],
        ..FactoryDraft::default()
    }
}

fn factory(draft: FactoryDraft) -> Factory {
    load_factory(&Source(draft), &NoVars).expect("a valid factory")
}

fn ctx<'a>(factory: &'a Factory, target: &'a Fake) -> SyncContext<'a> {
    SyncContext {
        factory,
        target,
        destination: "this machine",
        skills: &NoSkills,
    }
}

#[tokio::test]
async fn an_empty_orchestrator_plans_every_project_as_a_create() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(plan.blockers.is_empty() && plan.warnings.is_empty());
    let planned: Vec<_> = plan
        .changes
        .iter()
        .map(|change| (change.action, change.subject.as_str()))
        .collect();
    assert_eq!(
        planned,
        [(PlanAction::Create, "fogon"), (PlanAction::Create, "web")]
    );
    // Nothing is written by planning.
    assert!(fake.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_project_carries_its_repos_key_prefix_limits_and_prompt() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    let fogon = &plan.changes[0].project;
    assert_eq!(fogon.key_prefix.as_str(), "FOGO");
    assert_eq!(fogon.repos.len(), 1);
    assert!(fogon.repos[0].home);
    assert_eq!(fogon.profile.provider, "claude-code");
    assert_eq!(fogon.profile.model.as_deref(), Some("opus"));
    assert_eq!(fogon.profile.effort.as_deref(), Some("high"));
    assert_eq!(fogon.profile.limits_tokens, Some(400_000));
    assert_eq!(fogon.profile.limits_minutes, Some(60));
    let prompt = fogon.profile.system_prompt.as_deref().unwrap();
    assert!(prompt.contains("project \"fogon\""), "{prompt}");
    assert!(prompt.contains("CI is green"), "{prompt}");
}

#[tokio::test]
async fn an_explicit_prefix_wins_and_a_derived_one_that_is_taken_gets_a_digit() {
    let mut draft = draft();
    draft.projects[1].key_prefix = Some("FOGO".into());
    let (factory, fake) = (factory(draft), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    let prefixes: Vec<_> = plan
        .changes
        .iter()
        .map(|change| change.project.key_prefix.as_str().to_owned())
        .collect();
    // "web" asked for FOGO, so "fogon" derived from its name gets the next free one.
    assert_eq!(prefixes, ["FOGO2", "FOGO"]);
}

#[tokio::test]
async fn applying_with_the_reviewed_fingerprint_writes_and_a_second_plan_is_empty() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    let report = apply_sync(&ctx(&factory, &fake), &plan.fingerprint)
        .await
        .unwrap();
    assert_eq!(report.failure, None);
    assert_eq!(
        report.changes,
        [
            (PlanAction::Create, "fogon".to_owned()),
            (PlanAction::Create, "web".to_owned())
        ]
    );
    let again = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(again.changes.is_empty(), "{again:?}");
    assert!(again.render().contains("No changes"));
}

#[tokio::test]
async fn a_changed_file_updates_only_what_differs_and_lists_the_fields() {
    let (first, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&first, &fake)).await.unwrap();
    apply_sync(&ctx(&first, &fake), &plan.fingerprint)
        .await
        .unwrap();

    let mut changed = draft();
    changed.agent_profiles[0].model = Some("sonnet".into());
    changed.projects[1].repos.push(RepoDraft {
        url: "https://github.com/acme/api".into(),
        home: None,
    });
    let second = factory(changed);
    let plan = plan_sync(&ctx(&second, &fake)).await.unwrap();
    let updates: Vec<_> = plan
        .changes
        .iter()
        .map(|change| {
            let fields: Vec<_> = change.fields.iter().map(|f| f.name.as_str()).collect();
            (change.action, change.subject.as_str(), fields)
        })
        .collect();
    assert_eq!(
        updates,
        [
            (PlanAction::Update, "fogon", vec!["model"]),
            (PlanAction::Update, "web", vec!["repos", "model", "prompt"]),
        ]
    );
    assert!(plan.render().contains("model: opus → sonnet"));
}

#[tokio::test]
async fn what_the_file_does_not_set_is_kept_from_the_orchestrator() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    apply_sync(&ctx(&factory, &fake), &plan.fingerprint)
        .await
        .unwrap();
    {
        let mut projects = fake.projects.lock().unwrap();
        projects[0].max_concurrent_runs = 3;
        projects[0].profile.label = Some("mac".to_owned());
        projects[0].profile.retry_lost = true;
    }
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(plan.changes.is_empty(), "{plan:?}");
}

#[tokio::test]
async fn a_project_only_the_orchestrator_has_is_a_warning_and_is_left_alone() {
    let (factory, fake) = (factory(draft()), Fake::default());
    fake.projects.lock().unwrap().push(WorkProject::new(
        "old",
        crate::work::domain::KeyPrefix::new("OLD").unwrap(),
        crate::work::domain::AgentProfile::new("claude-code"),
    ));
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert_eq!(plan.warnings.len(), 1);
    assert!(plan.warnings[0].contains("old"), "{:?}", plan.warnings);
    assert_eq!(plan.changes.len(), 2);
}

#[tokio::test]
async fn a_prefix_another_project_has_in_the_orchestrator_blocks_the_plan() {
    let (factory, fake) = (factory(draft()), Fake::default());
    fake.projects.lock().unwrap().push(WorkProject::new(
        "other",
        crate::work::domain::KeyPrefix::new("FOGO").unwrap(),
        crate::work::domain::AgentProfile::new("claude-code"),
    ));
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert_eq!(plan.blockers.len(), 1, "{:?}", plan.blockers);
    assert!(plan.blockers[0].contains("FOGO"), "{:?}", plan.blockers);
    let refused = apply_sync(&ctx(&factory, &fake), &plan.fingerprint).await;
    assert!(matches!(refused, Err(SyncError::Blocked(_))));
    assert!(fake.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_stale_fingerprint_writes_nothing() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let refused = apply_sync(&ctx(&factory, &fake), "0000000000000000").await;
    assert!(matches!(
        refused,
        Err(SyncError::FingerprintMismatch { .. })
    ));
    assert!(fake.writes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_fingerprint_follows_the_destination_and_the_content() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let local = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    let remote = plan_sync(&SyncContext {
        destination: "https://fogon.example.com",
        ..ctx(&factory, &fake)
    })
    .await
    .unwrap();
    assert_ne!(local.fingerprint, remote.fingerprint);
    let mut changed = draft();
    changed.projects[0].done_criteria = vec!["tests pass".into()];
    let other = plan_sync(&ctx(factory_of(changed), &fake)).await.unwrap();
    assert_ne!(local.fingerprint, other.fingerprint);
    assert_eq!(local.fingerprint.len(), 16);
}

fn factory_of(draft: FactoryDraft) -> &'static Factory {
    Box::leak(Box::new(factory(draft)))
}

#[tokio::test]
async fn the_first_failure_stops_the_apply_and_the_report_says_what_was_done() {
    let (factory, fake) = (factory(draft()), Fake::default());
    *fake.fail_on.lock().unwrap() = Some("web".to_owned());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    let report = apply_sync(&ctx(&factory, &fake), &plan.fingerprint)
        .await
        .unwrap();
    assert_eq!(report.changes, [(PlanAction::Create, "fogon".to_owned())]);
    assert!(matches!(report.failure, Some(SyncError::Target(_))));
}

#[tokio::test]
async fn the_text_of_the_plan_names_the_destination_the_counts_and_the_apply_command() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    let text = plan.render();
    assert!(text.starts_with("Orchestrator: this machine"), "{text}");
    assert!(text.contains("+ create fogon"), "{text}");
    assert!(text.contains("Plan: 2 to create, 0 to update."), "{text}");
    assert!(
        text.contains(&format!("fogon sync --apply {}", plan.fingerprint)),
        "{text}"
    );
}

#[tokio::test]
async fn a_key_prefix_change_on_a_project_with_tickets_is_a_blocker_of_the_plan() {
    let (first, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&first, &fake)).await.unwrap();
    apply_sync(&ctx(&first, &fake), &plan.fingerprint)
        .await
        .unwrap();
    fake.with_tickets.lock().unwrap().push("web".to_owned());

    let mut changed = draft();
    changed.projects[1].key_prefix = Some("SITE".into());
    changed.agent_profiles[0].model = Some("sonnet".into());
    let second = factory(changed);
    let plan = plan_sync(&ctx(&second, &fake)).await.unwrap();
    assert_eq!(plan.blockers.len(), 1, "{plan:?}");
    assert!(
        plan.blockers[0].contains("project web has tickets")
            && plan.blockers[0].contains("from WEB to SITE"),
        "{}",
        plan.blockers[0]
    );
    // The blocked project is not planned as an update that would fail halfway through.
    assert!(
        plan.changes.iter().all(|change| change.subject != "web"),
        "{:?}",
        plan.changes
    );
    // Without tickets the same change is an ordinary update.
    fake.with_tickets.lock().unwrap().clear();
    let plan = plan_sync(&ctx(&second, &fake)).await.unwrap();
    assert!(plan.blockers.is_empty(), "{plan:?}");
    assert!(plan.changes.iter().any(|change| change.subject == "web"));
}
