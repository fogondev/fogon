//! `fogon sync` as "apply the configuration": the plan, its fingerprint and the apply, against a
//! fake orchestrator that keeps projects in memory.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::await_holding_lock
)] // test code may panic

use super::*;
use crate::factory::domain::{
    AgentProfileDraft, Factory, FactoryDraft, LimitsDraft, ProjectDraft, RepoDraft,
};
use crate::work::domain::AgentName;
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

/// The orchestrator, in memory: the fake of the apply tests, which behaves like the control plane
/// where it matters (a project apply copies its profile onto its default agent).
type Fake = super::apply_tests::Fake;

impl Fake {
    fn projects(&self) -> std::sync::MutexGuard<'_, super::apply_tests::State> {
        self.0.lock().unwrap()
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
    assert!(fake.projects().writes.is_empty());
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
        let mut state = fake.projects();
        state.projects[0].max_concurrent_runs = 3;
        state.projects[0].profile.label = Some("mac".to_owned());
        state.projects[0].profile.retry_lost = true;
    }
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(plan.changes.is_empty(), "{plan:?}");
}

#[tokio::test]
async fn a_project_only_the_orchestrator_has_is_a_warning_and_is_left_alone() {
    let (factory, fake) = (factory(draft()), Fake::default());
    fake.projects().projects.push(WorkProject::new(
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
    fake.projects().projects.push(WorkProject::new(
        "other",
        crate::work::domain::KeyPrefix::new("FOGO").unwrap(),
        crate::work::domain::AgentProfile::new("claude-code"),
    ));
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert_eq!(plan.blockers.len(), 1, "{:?}", plan.blockers);
    assert!(plan.blockers[0].contains("FOGO"), "{:?}", plan.blockers);
    let refused = apply_sync(&ctx(&factory, &fake), &plan.fingerprint).await;
    assert!(matches!(refused, Err(SyncError::Blocked(_))));
    assert!(fake.projects().writes.is_empty());
}

#[tokio::test]
async fn a_stale_fingerprint_writes_nothing() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let refused = apply_sync(&ctx(&factory, &fake), "0000000000000000").await;
    assert!(matches!(
        refused,
        Err(SyncError::FingerprintMismatch { .. })
    ));
    assert!(fake.projects().writes.is_empty());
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
    fake.projects().fail_on = Some("web".to_owned());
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
    fake.projects().with_tickets.push("web".to_owned());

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
    fake.projects().with_tickets.clear();
    let plan = plan_sync(&ctx(&second, &fake)).await.unwrap();
    assert!(plan.blockers.is_empty(), "{plan:?}");
    assert!(plan.changes.iter().any(|change| change.subject == "web"));
}

// ---- T2.4c: the legacy definitions become agents and assignments (D139)

async fn applied(factory: &Factory, fake: &Fake) -> ApplyReport {
    let plan = plan_sync(&ctx(factory, fake)).await.unwrap();
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let report = apply_sync(&ctx(factory, fake), &plan.fingerprint)
        .await
        .unwrap();
    assert_eq!(report.failure, None);
    report
}

#[tokio::test]
async fn a_legacy_profile_in_use_becomes_one_agent_the_default_of_its_projects() {
    let (factory, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    // The agent first, then the projects.
    assert_eq!(
        plan.agent_changes
            .iter()
            .map(|c| (c.kind, c.verb(), c.subject.as_str()))
            .collect::<Vec<_>>(),
        [("agent", "create", "default")]
    );
    let report = applied(&factory, &fake).await;
    assert_eq!(
        report.lines,
        [
            "create agent default",
            "create project fogon",
            "create project web"
        ]
    );
    let state = fake.projects();
    let names: Vec<_> = state.agents.iter().map(|a| a.name.to_string()).collect();
    assert_eq!(names, ["default"]);
    let agent = &state.agents[0];
    assert_eq!(agent.profile.model.as_deref(), Some("opus"));
    assert_eq!(agent.profile.limits_minutes, Some(60));
    for project in &state.projects {
        assert_eq!(project.default_agent.as_ref(), Some(&agent.name));
        assert!(state.assigned[&project.name].contains(&agent.name));
        // The rendered prompt is the project's own, byte for byte what the plan carried.
        assert!(
            project
                .profile
                .system_prompt
                .as_deref()
                .unwrap()
                .contains(&format!("project \"{}\"", project.name))
        );
    }
    drop(state);
    let again = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(again.is_empty(), "{again:?}");
}

#[tokio::test]
async fn an_agent_edited_in_the_app_keeps_what_sync_does_not_own() {
    let (factory, fake) = (factory(draft()), Fake::default());
    applied(&factory, &fake).await;
    {
        let mut state = fake.projects();
        let agent = &mut state.agents[0];
        agent.instructions = "Edited in the app.".to_owned();
        agent.skills = vec!["security".to_owned()];
        agent.max_parallel_runs = Some(5);
        agent.talk.enabled = !agent.talk.enabled;
    }
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(plan.is_empty(), "{plan:?}");
    // A change of the legacy profile still reaches it, and only those fields change.
    let mut changed = draft();
    changed.agent_profiles[0].model = Some("sonnet".into());
    let second = self::factory(changed);
    applied(&second, &fake).await;
    let state = fake.projects();
    let agent = &state.agents[0];
    assert_eq!(agent.profile.model.as_deref(), Some("sonnet"));
    assert_eq!(agent.instructions, "Edited in the app.");
    assert_eq!(agent.skills, ["security"]);
    assert_eq!(agent.max_parallel_runs, Some(5));
}

#[tokio::test]
async fn the_note_lists_the_agents_sync_overwrites_and_a_model_change_is_in_the_plan() {
    let (first, fake) = (factory(draft()), Fake::default());
    let plan = plan_sync(&ctx(&first, &fake)).await.unwrap();
    assert_eq!(plan.notes.len(), 1);
    let note = &plan.notes[0];
    assert!(
        note.starts_with(
            "agent_profiles in factory.yaml are deprecated (D139): run `fogon export` and remove them; until then sync overwrites these fields of: default"
        ),
        "{note}"
    );
    applied(&first, &fake).await;
    let mut changed = draft();
    changed.agent_profiles[0].model = Some("sonnet".into());
    let second = factory(changed);
    let plan = plan_sync(&ctx(&second, &fake)).await.unwrap();
    assert_eq!(
        plan.agent_changes
            .iter()
            .map(|c| (c.verb(), c.subject.as_str(), c.fields[0].name.as_str()))
            .collect::<Vec<_>>(),
        [("update", "default", "model")]
    );
    assert!(plan.render().contains("model: opus → sonnet"));
    assert!(plan.render().contains("deprecated (D139)"));
}

#[tokio::test]
async fn a_project_keeps_the_default_agent_it_has_and_that_agent_gets_the_legacy_fields() {
    let (first, fake) = (factory(draft()), Fake::default());
    applied(&first, &fake).await;
    // The app made another agent the default of `web` and edited it.
    {
        let mut state = fake.projects();
        let mut other = state.agents[0].clone();
        other.name = AgentName::new("reviewer").unwrap();
        other.instructions = "Review.".to_owned();
        state.agents.push(other);
        let reviewer = AgentName::new("reviewer").unwrap();
        state
            .assigned
            .get_mut("web")
            .unwrap()
            .insert(reviewer.clone());
        state
            .projects
            .iter_mut()
            .find(|p| p.name == "web")
            .unwrap()
            .default_agent = Some(reviewer);
    }
    let mut changed = draft();
    changed.agent_profiles[0].model = Some("sonnet".into());
    let second = factory(changed);
    let plan = plan_sync(&ctx(&second, &fake)).await.unwrap();
    // No agent is created or renamed: both default agents get the legacy model.
    assert_eq!(
        plan.agent_changes
            .iter()
            .map(|c| (c.verb(), c.subject.as_str()))
            .collect::<Vec<_>>(),
        [("update", "default"), ("update", "reviewer")]
    );
    applied(&second, &fake).await;
    let state = fake.projects();
    let reviewer = state.agents.iter().find(|a| a.name.as_str() == "reviewer");
    assert_eq!(reviewer.unwrap().profile.model.as_deref(), Some("sonnet"));
    assert_eq!(reviewer.unwrap().instructions, "Review.");
    assert_eq!(state.agents.len(), 2);
}

#[tokio::test]
async fn two_projects_that_share_an_agent_with_different_profiles_block_the_plan() {
    let mut two = draft();
    two.agent_profiles.push(AgentProfileDraft {
        name: "careful".into(),
        provider: "claude-code".into(),
        model: Some("haiku".into()),
        ..AgentProfileDraft::default()
    });
    two.projects[1].agent_profile = Some("careful".into());
    let (factory, fake) = (factory(two), Fake::default());
    // Each profile is its own agent: nothing shared, nothing blocked.
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let created: Vec<_> = plan
        .agent_changes
        .iter()
        .map(|c| c.subject.as_str())
        .collect();
    assert_eq!(created, ["careful", "default"]);
    applied(&factory, &fake).await;
    // Now `web` (careful) is told to use the agent of `fogon` (default) by the orchestrator.
    {
        let mut state = fake.projects();
        let default = AgentName::new("default").unwrap();
        state
            .assigned
            .get_mut("web")
            .unwrap()
            .insert(default.clone());
        state
            .projects
            .iter_mut()
            .find(|p| p.name == "web")
            .unwrap()
            .default_agent = Some(default);
    }
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert_eq!(plan.blockers.len(), 1, "{:?}", plan.blockers);
    assert!(
        plan.blockers[0].contains("agent default")
            && plan.blockers[0].contains("different agent profiles"),
        "{}",
        plan.blockers[0]
    );
}

#[tokio::test]
async fn the_prompt_is_rendered_with_the_harness_of_the_default_agent_else_the_profiles() {
    let (factory, fake) = (factory(draft()), Fake::default());
    applied(&factory, &fake).await;
    let prompt_of = |fake: &Fake, name: &str| {
        let state = fake.projects();
        let project = state.projects.iter().find(|p| p.name == name).unwrap();
        project.profile.system_prompt.clone().unwrap()
    };
    // The profile says nothing: lean, no working loop.
    assert!(!prompt_of(&fake, "fogon").contains("## How to work"));

    // The app sets the agent's harness: the next sync renders the prompt with it.
    fake.projects().agents[0].harness = Some("guided".to_owned());
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert_eq!(plan.changes.len(), 2, "{}", plan.render());
    applied(&factory, &fake).await;
    assert!(prompt_of(&fake, "fogon").contains("## How to work"));
    assert!(prompt_of(&fake, "web").contains("## How to work"));
    assert!(plan_sync(&ctx(&factory, &fake)).await.unwrap().is_empty());

    // A lean agent beats a profile that says guided.
    let mut guided = draft();
    guided.agent_profiles[0].harness = Some("guided".into());
    let guided = self::factory(guided);
    fake.projects().agents[0].harness = Some("lean".to_owned());
    applied(&guided, &fake).await;
    assert!(!prompt_of(&fake, "fogon").contains("## How to work"));

    // Without an agent harness, the profile's applies again.
    fake.projects().agents[0].harness = None;
    applied(&guided, &fake).await;
    assert!(prompt_of(&fake, "fogon").contains("## How to work"));
}

fn repos_of(fake: &Fake, name: &str) -> Vec<String> {
    let state = fake.projects();
    let project = state.projects.iter().find(|p| p.name == name).unwrap();
    project.repos.iter().map(|r| r.url.clone()).collect()
}

#[tokio::test]
async fn a_folder_project_keeps_the_repos_of_the_orchestrator_and_sync_warns_about_the_drift() {
    let seeded = factory(draft()).with_folder_projects(&["web"]);
    let fake = Fake::default();
    applied(&seeded, &fake).await;
    // The file is edited later: a new repository for `web` and another one for `fogon`.
    let mut edited = draft();
    edited.projects[0].repos[0].url = "https://github.com/fogondev/moved".into();
    edited.projects[1].repos[0].url = "https://github.com/acme/web-moved".into();
    let drifted = factory(edited).with_folder_projects(&["web"]);
    let plan = plan_sync(&ctx(&drifted, &fake)).await.unwrap();
    // `web` came from a folder: the orchestrator wins and the plan only warns.
    assert!(
        plan.warnings
            .iter()
            .any(|w| w.contains("project web lists other repositories")),
        "{:?}",
        plan.warnings
    );
    assert!(
        !plan
            .warnings
            .iter()
            .any(|w| w.contains("project fogon lists"))
    );
    // `fogon` is listed in factory.yaml (legacy): the file still owns its repositories.
    assert_eq!(
        plan.changes
            .iter()
            .map(|c| c.subject.as_str())
            .collect::<Vec<_>>(),
        ["fogon"]
    );
    applied(&drifted, &fake).await;
    assert_eq!(repos_of(&fake, "web"), ["https://github.com/acme/web"]);
    assert_eq!(
        repos_of(&fake, "fogon"),
        ["https://github.com/fogondev/moved"]
    );
}

#[tokio::test]
async fn a_folder_project_that_is_not_in_the_orchestrator_yet_is_seeded_from_its_file() {
    let factory = factory(draft()).with_folder_projects(&["web"]);
    let fake = Fake::default();
    let plan = plan_sync(&ctx(&factory, &fake)).await.unwrap();
    assert!(plan.warnings.is_empty(), "{:?}", plan.warnings);
    applied(&factory, &fake).await;
    assert_eq!(repos_of(&fake, "web"), ["https://github.com/acme/web"]);
}

#[tokio::test]
async fn done_criteria_and_base_branch_come_from_the_repo_file_at_every_sync() {
    let fake = Fake::default();
    let first = factory(draft()).with_folder_projects(&["web"]);
    applied(&first, &fake).await;
    let prompt_of = |fake: &Fake| {
        let state = fake.projects();
        let project = state.projects.iter().find(|p| p.name == "web").unwrap();
        project.profile.system_prompt.clone().unwrap()
    };
    assert!(prompt_of(&fake).contains("CI is green"));
    // The repo's file changed its criteria and branch: the next sync renders them, and it also
    // drifted the repositories, which stay.
    let mut edited = draft();
    edited.projects[1].done_criteria = vec!["Docs are updated".into()];
    edited.projects[1].base_branch = Some("main".into());
    edited.projects[1].repos[0].url = "https://github.com/acme/elsewhere".into();
    let second = factory(edited).with_folder_projects(&["web"]);
    applied(&second, &fake).await;
    let prompt = prompt_of(&fake);
    assert!(prompt.contains("Docs are updated"), "{prompt}");
    assert!(!prompt.contains("CI is green"), "{prompt}");
    assert!(prompt.contains("Pull requests target `main`"), "{prompt}");
    assert!(prompt.contains("https://github.com/acme/web"), "{prompt}");
    assert!(!prompt.contains("elsewhere"), "{prompt}");
}
