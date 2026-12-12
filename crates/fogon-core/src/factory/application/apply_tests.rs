//! `fogon apply` and `fogon export` as plan and execution, against a fake orchestrator that keeps
//! agents, projects and assignments in memory and behaves like the control plane where it
//! matters (a project apply copies its profile onto its default agent).

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)] // test code may panic

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;

use async_trait::async_trait;

use super::*;
use crate::work::application::{AgentOverrides, WorkError};
use crate::work::domain::{
    Agent, AgentName, AgentProfile, CanCreate, Guardrails, KeyPrefix, Project, Repo, TalkConfig,
    Trigger, TriggerName, TriggerSource, WorkspaceName,
};

#[derive(Default)]
pub(super) struct State {
    pub(super) agents: Vec<Agent>,
    pub(super) projects: Vec<Project>,
    pub(super) assigned: BTreeMap<String, BTreeSet<AgentName>>,
    pub(super) with_tickets: Vec<String>,
    pub(super) writes: Vec<String>,
    /// The write of this project's apply fails.
    pub(super) fail_on: Option<String>,
    pub(super) triggers: Vec<Trigger>,
    /// The orchestrator keeps no triggers (one from before them).
    pub(super) no_triggers: bool,
}

#[derive(Default)]
pub(super) struct Fake(pub(super) Mutex<State>);

impl Fake {
    fn writes(&self) -> Vec<String> {
        self.0.lock().unwrap().writes.clone()
    }
}

fn name(text: &str) -> AgentName {
    AgentName::new(text).unwrap()
}

fn profile(model: &str) -> AgentProfile {
    let mut profile = AgentProfile::new("claude-code");
    profile.model = Some(model.to_owned());
    profile
}

fn agent(text: &str, model: &str) -> Agent {
    let mut agent = Agent::new(WorkspaceName::default(), name(text), profile(model), 1);
    agent.instructions = format!("You are {text}.");
    agent.template = Some("generic".to_owned());
    agent
}

fn declared_agent(text: &str, model: &str) -> DeclaredAgent {
    DeclaredAgent {
        name: name(text),
        template: Some("generic".to_owned()),
        instructions: format!("You are {text}."),
        profile: profile(model),
        skills: Vec::new(),
        max_parallel_runs: None,
        talk: TalkConfig::default(),
        guardrails: Guardrails::default(),
        sandbox_image: None,
        mcp_servers: Vec::new(),
        harness: None,
        can_create: None,
    }
}

fn declared_project(text: &str, prefix: &str, default: &str, agents: &[&str]) -> DeclaredProject {
    DeclaredProject {
        name: text.to_owned(),
        key_prefix: KeyPrefix::new(prefix).unwrap(),
        repos: vec![Repo {
            url: format!("https://github.com/acme/{text}"),
            home: true,
        }],
        max_concurrent_runs: Some(2),
        default_agent: Some(name(default)),
        agents: Some(agents.iter().map(|a| name(a)).collect()),
        guardrails: None,
    }
}

fn file(agents: Vec<DeclaredAgent>, projects: Vec<DeclaredProject>) -> Declared {
    Declared {
        workspace: WorkspaceName::default(),
        agents,
        projects,
        triggers: Vec::new(),
    }
}

#[async_trait]
impl DeclarativeTarget for Fake {
    fn keeps_triggers(&self) -> bool {
        !self.0.lock().unwrap().no_triggers
    }

    async fn triggers(&self) -> Result<Vec<Trigger>, WorkError> {
        Ok(self.0.lock().unwrap().triggers.clone())
    }

    async fn put_trigger(&self, trigger: &Trigger) -> Result<(), WorkError> {
        let mut state = self.0.lock().unwrap();
        state.writes.push(format!("put_trigger {}", trigger.name));
        let mut stored = trigger.clone();
        stored.created_at = 7;
        match state.triggers.iter_mut().find(|t| t.name == trigger.name) {
            Some(slot) => *slot = stored,
            None => state.triggers.push(stored),
        }
        Ok(())
    }

    async fn agents(&self) -> Result<Vec<Agent>, WorkError> {
        Ok(self.0.lock().unwrap().agents.clone())
    }

    async fn projects(&self) -> Result<Vec<Project>, WorkError> {
        Ok(self.0.lock().unwrap().projects.clone())
    }

    async fn assigned(&self, project: &str) -> Result<Vec<AgentName>, WorkError> {
        let state = self.0.lock().unwrap();
        Ok(state
            .assigned
            .get(project)
            .map_or_else(Vec::new, |set| set.iter().cloned().collect()))
    }

    async fn has_tickets(&self, project: &str) -> Result<bool, WorkError> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .with_tickets
            .iter()
            .any(|p| p == project))
    }

    async fn create_agent(
        &self,
        name: &AgentName,
        template: Option<&str>,
        overrides: AgentOverrides,
    ) -> Result<Agent, WorkError> {
        let mut state = self.0.lock().unwrap();
        state.writes.push(format!("create_agent {name}"));
        // The template caps parallel runs at 3; an override can raise it, never remove it.
        let mut made = Agent::new(
            WorkspaceName::default(),
            name.clone(),
            overrides.profile.unwrap_or_else(|| profile("template")),
            1,
        );
        made.instructions = overrides.instructions.unwrap_or_default();
        made.skills = overrides.skills.unwrap_or_default();
        made.max_parallel_runs = overrides.max_parallel_runs.or(Some(3));
        made.talk = overrides.talk.unwrap_or_default();
        made.guardrails = overrides.guardrails.unwrap_or_default();
        made.sandbox_image = overrides.sandbox_image;
        made.mcp_servers = overrides.mcp_servers.unwrap_or_default();
        made.harness = overrides.harness;
        made.can_create = overrides.can_create;
        made.template = Some(template.unwrap_or("generic").to_owned());
        state.agents.push(made.clone());
        Ok(made)
    }

    async fn edit_agent(&self, agent: &Agent) -> Result<(), WorkError> {
        let mut state = self.0.lock().unwrap();
        state.writes.push(format!("edit_agent {}", agent.name));
        let slot = state
            .agents
            .iter_mut()
            .find(|a| a.name == agent.name)
            .ok_or(WorkError::NotFound {
                kind: "agent",
                id: agent.name.to_string(),
            })?;
        // An edit never changes the template.
        let template = slot.template.clone();
        *slot = agent.clone();
        slot.template = template;
        Ok(())
    }

    async fn apply_project(&self, project: Project) -> Result<(), WorkError> {
        let mut state = self.0.lock().unwrap();
        if state.fail_on.as_deref() == Some(project.name.as_str()) {
            return Err(WorkError::Unavailable("down".to_owned()));
        }
        state.writes.push(format!("apply_project {}", project.name));
        if let Some(default) = &project.default_agent {
            if let Some(agent) = state.agents.iter_mut().find(|a| &a.name == default) {
                agent.profile = project.profile.clone();
            }
            state
                .assigned
                .entry(project.name.clone())
                .or_default()
                .insert(default.clone());
        }
        state.projects.retain(|p| p.name != project.name);
        state.projects.push(project);
        Ok(())
    }

    async fn assign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut state = self.0.lock().unwrap();
        state.writes.push(format!("assign {agent} {project}"));
        state
            .assigned
            .entry(project.to_owned())
            .or_default()
            .insert(agent.clone());
        Ok(())
    }

    async fn unassign_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut state = self.0.lock().unwrap();
        state.writes.push(format!("unassign {agent} {project}"));
        if let Some(set) = state.assigned.get_mut(project) {
            set.remove(agent);
        }
        Ok(())
    }

    async fn set_default_agent(&self, project: &str, agent: &AgentName) -> Result<(), WorkError> {
        let mut state = self.0.lock().unwrap();
        state.writes.push(format!("default {agent} {project}"));
        state
            .assigned
            .entry(project.to_owned())
            .or_default()
            .insert(agent.clone());
        if let Some(found) = state.projects.iter_mut().find(|p| p.name == project) {
            found.default_agent = Some(agent.clone());
        }
        Ok(())
    }
}

async fn plan(declared: &Declared, fake: &Fake) -> DeclPlan {
    plan_declared(declared, fake, "test").await.unwrap()
}

#[tokio::test]
async fn an_empty_orchestrator_gets_agents_then_projects_then_assignments_then_defaults() {
    let fake = Fake::default();
    let declared = file(
        vec![
            declared_agent("reviewer", "opus"),
            declared_agent("dev", "sonnet"),
        ],
        vec![declared_project(
            "shop",
            "SHOP",
            "dev",
            &["dev", "reviewer"],
        )],
    );
    let plan = plan(&declared, &fake).await;
    assert!(plan.blockers.is_empty(), "{:?}", plan.blockers);
    let order: Vec<(&str, DeclAction)> = plan.changes.iter().map(|c| (c.kind, c.action)).collect();
    assert_eq!(
        order,
        vec![
            ("agent", DeclAction::Create),
            ("agent", DeclAction::Create),
            ("project", DeclAction::Create),
            ("assignment", DeclAction::Assign),
        ]
    );
    // Agents by name, not in file order.
    assert_eq!(plan.changes[0].subject, "dev");
    assert_eq!(plan.changes[1].subject, "reviewer");
    assert_eq!(plan.changes[3].subject, "reviewer → shop");
}

#[tokio::test]
async fn applying_creates_everything_and_a_second_apply_plans_nothing() {
    let fake = Fake::default();
    let declared = file(
        vec![
            declared_agent("dev", "sonnet"),
            declared_agent("reviewer", "opus"),
        ],
        vec![declared_project(
            "shop",
            "SHOP",
            "dev",
            &["dev", "reviewer"],
        )],
    );
    let report = apply_declared(&declared, &fake, "test").await.unwrap();
    assert!(report.failure.is_none());
    assert_eq!(report.applied.len(), 4);
    let again = plan(&declared, &fake).await;
    assert!(again.changes.is_empty(), "{}", again.render());
    assert!(again.render().contains("No changes"));
    let before = fake.writes().len();
    let report = apply_declared(&declared, &fake, "test").await.unwrap();
    assert!(report.applied.is_empty());
    assert_eq!(fake.writes().len(), before, "a no-op writes nothing");
}

#[tokio::test]
async fn an_agent_created_with_no_cap_does_not_keep_the_cap_of_its_template() {
    let fake = Fake::default();
    let declared = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&declared, &fake, "test").await.unwrap();
    assert_eq!(fake.0.lock().unwrap().agents[0].max_parallel_runs, None);
    assert!(plan(&declared, &fake).await.changes.is_empty());
}

#[tokio::test]
async fn the_export_of_the_live_state_plans_nothing() {
    let fake = Fake::default();
    let declared = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    // An agent edited by hand since.
    fake.0.lock().unwrap().agents[0].profile.model = Some("haiku".to_owned());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported.agents[0].profile.model.as_deref(), Some("haiku"));
    assert!(plan(&exported, &fake).await.changes.is_empty());
}

#[tokio::test]
async fn export_leaves_the_rendered_prompt_out_and_apply_keeps_it() {
    let fake = Fake::default();
    let declared = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    {
        let mut state = fake.0.lock().unwrap();
        state.projects[0].profile.system_prompt = Some("rendered by sync".to_owned());
        state.agents[0].profile.system_prompt = Some("rendered by sync".to_owned());
    }
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported.agents[0].profile.system_prompt, None);
    // A change to the project keeps the prompt.
    let mut changed = declared.clone();
    changed.projects[0].max_concurrent_runs = Some(5);
    changed.agents[0].profile.model = Some("opus".to_owned());
    apply_declared(&changed, &fake, "test").await.unwrap();
    let state = fake.0.lock().unwrap();
    assert_eq!(
        state.projects[0].profile.system_prompt.as_deref(),
        Some("rendered by sync")
    );
    assert_eq!(
        state.agents[0].profile.system_prompt.as_deref(),
        Some("rendered by sync")
    );
    assert_eq!(state.agents[0].profile.model.as_deref(), Some("opus"));
}

#[tokio::test]
async fn editing_an_agent_and_a_project_runs_agents_first_and_the_project_keeps_the_agent_edit() {
    let fake = Fake::default();
    let declared = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    let mut changed = declared.clone();
    changed.agents[0].profile.model = Some("opus".to_owned());
    changed.projects[0].repos.push(Repo {
        url: "https://github.com/acme/shop-api".to_owned(),
        home: false,
    });
    let p = plan(&changed, &fake).await;
    assert_eq!(
        p.changes.iter().map(|c| c.kind).collect::<Vec<_>>(),
        ["agent", "project"]
    );
    assert_eq!(p.changes[0].action, DeclAction::Update);
    assert!(p.changes[0].fields.iter().any(|f| f.name == "model"));
    apply_declared(&changed, &fake, "test").await.unwrap();
    let state = fake.0.lock().unwrap();
    // The project apply copied its profile onto the default agent: it must be the edited one.
    assert_eq!(state.agents[0].profile.model.as_deref(), Some("opus"));
}

#[tokio::test]
async fn a_new_default_is_set_after_assignments_and_the_old_one_can_then_be_taken_off() {
    let fake = Fake::default();
    let declared = file(
        vec![
            declared_agent("dev", "sonnet"),
            declared_agent("lead", "opus"),
        ],
        vec![declared_project("shop", "SHOP", "dev", &["dev", "lead"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    let swapped = file(
        declared.agents.clone(),
        vec![declared_project("shop", "SHOP", "lead", &["lead"])],
    );
    let p = plan(&swapped, &fake).await;
    assert_eq!(
        p.changes.iter().map(|c| c.action).collect::<Vec<_>>(),
        [DeclAction::SetDefault, DeclAction::Unassign]
    );
    apply_declared(&swapped, &fake, "test").await.unwrap();
    assert!(plan(&swapped, &fake).await.changes.is_empty());
    let state = fake.0.lock().unwrap();
    assert_eq!(state.projects[0].default_agent, Some(name("lead")));
    assert_eq!(state.assigned["shop"], BTreeSet::from([name("lead")]));
}

#[tokio::test]
async fn a_project_without_agents_keeps_its_assignments_and_its_default() {
    let fake = Fake::default();
    let declared = file(
        vec![
            declared_agent("dev", "sonnet"),
            declared_agent("lead", "opus"),
        ],
        vec![declared_project("shop", "SHOP", "dev", &["dev", "lead"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    let mut lean = declared.clone();
    lean.projects[0].agents = None;
    lean.projects[0].default_agent = None;
    lean.projects[0].max_concurrent_runs = None;
    assert!(plan(&lean, &fake).await.changes.is_empty());
}

#[tokio::test]
async fn the_template_of_an_existing_agent_never_changes() {
    let fake = Fake::default();
    fake.0.lock().unwrap().agents.push(agent("dev", "sonnet"));
    let mut wanted = declared_agent("dev", "sonnet");
    wanted.template = Some("security".to_owned());
    let declared = file(vec![wanted], Vec::new());
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let mut edited = declared.clone();
    edited.agents[0].instructions = "new".to_owned();
    apply_declared(&edited, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].template.as_deref(),
        Some("generic")
    );
}

#[tokio::test]
async fn a_key_prefix_change_is_blocked_when_the_project_has_tickets() {
    let fake = Fake::default();
    let declared = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    fake.0.lock().unwrap().with_tickets.push("shop".to_owned());
    let renamed = file(
        declared.agents.clone(),
        vec![declared_project("shop", "STORE", "dev", &["dev"])],
    );
    let p = plan(&renamed, &fake).await;
    assert_eq!(p.blockers.len(), 1);
    assert!(p.blockers[0].contains("has tickets"));
    assert!(p.blockers[0].contains("SHOP"));
    let before = fake.writes().len();
    let error = apply_declared(&renamed, &fake, "test").await.unwrap_err();
    assert!(matches!(error, DeclError::Blocked(_)));
    assert_eq!(fake.writes().len(), before, "a blocked plan writes nothing");
}

#[tokio::test]
async fn a_prefix_used_by_another_project_and_unknown_agents_are_blocked() {
    let fake = Fake::default();
    let first = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&first, &fake, "test").await.unwrap();
    let second = file(
        first.agents.clone(),
        vec![
            declared_project("blog", "SHOP", "dev", &["dev"]),
            declared_project("docs", "DOCS", "ghost", &["ghost"]),
        ],
    );
    let p = plan(&second, &fake).await;
    assert!(
        p.blockers
            .iter()
            .any(|b| b.contains("is used by project shop"))
    );
    assert!(p.blockers.iter().any(|b| b.contains("agent ghost")));
}

#[tokio::test]
async fn a_new_project_needs_a_default_agent() {
    let fake = Fake::default();
    let mut project = declared_project("shop", "SHOP", "dev", &["dev"]);
    project.default_agent = None;
    let declared = file(vec![declared_agent("dev", "sonnet")], vec![project]);
    let p = plan(&declared, &fake).await;
    assert!(p.blockers.iter().any(|b| b.contains("default_agent")));
}

#[tokio::test]
async fn nothing_the_file_does_not_list_is_deleted() {
    let fake = Fake::default();
    let all = file(
        vec![
            declared_agent("dev", "sonnet"),
            declared_agent("lead", "opus"),
        ],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&all, &fake, "test").await.unwrap();
    let small = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    assert!(plan(&small, &fake).await.changes.is_empty());
}

#[tokio::test]
async fn the_same_agent_or_project_listed_twice_is_refused() {
    let fake = Fake::default();
    let declared = file(
        vec![declared_agent("dev", "a"), declared_agent("dev", "b")],
        Vec::new(),
    );
    let error = plan_declared(&declared, &fake, "test").await.unwrap_err();
    assert!(error.to_string().contains("listed twice"));
}

#[tokio::test]
async fn the_fingerprint_follows_the_plan() {
    let fake = Fake::default();
    let one = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    let two = file(vec![declared_agent("dev", "opus")], Vec::new());
    let a = plan(&one, &fake).await;
    assert_eq!(a.fingerprint, plan(&one, &fake).await.fingerprint);
    assert_ne!(a.fingerprint, plan(&two, &fake).await.fingerprint);
    assert!(a.render().contains(&a.fingerprint));
}

#[tokio::test]
async fn changing_a_project_and_its_default_at_once_leaves_each_agent_its_own_profile() {
    let fake = Fake::default();
    let declared = file(
        vec![
            declared_agent("dev", "sonnet"),
            declared_agent("lead", "opus"),
        ],
        vec![declared_project("shop", "SHOP", "dev", &["dev", "lead"])],
    );
    apply_declared(&declared, &fake, "test").await.unwrap();
    let mut changed = declared.clone();
    changed.projects[0].default_agent = Some(name("lead"));
    changed.projects[0].max_concurrent_runs = Some(7);
    apply_declared(&changed, &fake, "test").await.unwrap();
    {
        let state = fake.0.lock().unwrap();
        let model = |text: &str| {
            state
                .agents
                .iter()
                .find(|a| a.name.as_str() == text)
                .unwrap()
                .profile
                .model
                .clone()
        };
        assert_eq!(model("dev").as_deref(), Some("sonnet"));
        assert_eq!(model("lead").as_deref(), Some("opus"));
    }
    assert!(plan(&changed, &fake).await.changes.is_empty());
}

#[tokio::test]
async fn a_new_project_never_wipes_the_prompt_of_the_default_agent_it_shares() {
    let fake = Fake::default();
    let first = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    apply_declared(&first, &fake, "test").await.unwrap();
    // Sync rendered the agent's prompt since (D133).
    fake.0.lock().unwrap().agents[0].profile.system_prompt = Some("rendered".to_owned());
    let second = file(
        vec![declared_agent("dev", "sonnet")],
        vec![
            declared_project("shop", "SHOP", "dev", &["dev"]),
            declared_project("cart", "CART", "dev", &["dev"]),
        ],
    );
    apply_declared(&second, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0]
            .profile
            .system_prompt
            .as_deref(),
        Some("rendered")
    );
}

#[tokio::test]
async fn skills_are_compared_one_by_one_not_as_joined_text() {
    let fake = Fake::default();
    let mut one = declared_agent("dev", "sonnet");
    one.skills = vec!["a, b".to_owned()];
    apply_declared(&file(vec![one], Vec::new()), &fake, "test")
        .await
        .unwrap();
    let mut two = declared_agent("dev", "sonnet");
    two.skills = vec!["a".to_owned(), "b".to_owned()];
    let planned = plan(&file(vec![two], Vec::new()), &fake).await;
    assert!(!planned.changes.is_empty(), "{}", planned.render());
}

fn deny(text: &str) -> Guardrails {
    let mut g = Guardrails::default();
    g.commands.deny = vec![crate::work::domain::CommandPattern::new(text).unwrap()];
    g
}

#[tokio::test]
async fn guardrails_of_agents_and_projects_are_applied_exported_and_stable() {
    let fake = Fake::default();
    let mut dev = declared_agent("dev", "sonnet");
    dev.guardrails = deny("rm -rf");
    let mut shop = declared_project("shop", "SHOP", "dev", &["dev"]);
    shop.guardrails = Some(deny("git push --force"));
    let declared = file(vec![dev], vec![shop]);

    apply_declared(&declared, &fake, "test").await.unwrap();
    {
        let state = fake.0.lock().unwrap();
        assert_eq!(state.agents[0].guardrails, deny("rm -rf"));
        assert_eq!(state.projects[0].guardrails, deny("git push --force"));
    }
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported, declared.clone().canonical());
    assert!(plan(&exported, &fake).await.changes.is_empty());

    // Changing one is a plan with the field named; the other is untouched.
    let mut changed = declared.clone();
    changed.agents[0].guardrails = deny("rm -rf /");
    let plan = plan(&changed, &fake).await;
    assert_eq!(plan.changes.len(), 1, "{}", plan.render());
    assert!(
        plan.changes[0]
            .fields
            .iter()
            .any(|f| f.name == "guardrails")
    );
    apply_declared(&changed, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().projects[0].guardrails,
        deny("git push --force")
    );
}

#[tokio::test]
async fn a_project_that_declares_no_guardrails_keeps_them_and_an_empty_block_clears_them() {
    let fake = Fake::default();
    let mut shop = declared_project("shop", "SHOP", "dev", &["dev"]);
    shop.guardrails = Some(deny("git push --force"));
    let with = file(vec![declared_agent("dev", "sonnet")], vec![shop.clone()]);
    apply_declared(&with, &fake, "test").await.unwrap();

    shop.guardrails = None;
    let without = file(vec![declared_agent("dev", "sonnet")], vec![shop.clone()]);
    assert!(plan(&without, &fake).await.changes.is_empty(), "kept");

    shop.guardrails = Some(Guardrails::default());
    let cleared = file(vec![declared_agent("dev", "sonnet")], vec![shop]);
    apply_declared(&cleared, &fake, "test").await.unwrap();
    assert!(fake.0.lock().unwrap().projects[0].guardrails.is_empty());
}

#[tokio::test]
async fn an_agent_in_the_file_without_guardrails_has_none() {
    let fake = Fake::default();
    let mut dev = declared_agent("dev", "sonnet");
    dev.guardrails = deny("rm -rf");
    apply_declared(&file(vec![dev], Vec::new()), &fake, "test")
        .await
        .unwrap();
    let bare = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&bare, &fake, "test").await.unwrap();
    assert!(fake.0.lock().unwrap().agents[0].guardrails.is_empty());
}

#[tokio::test]
async fn the_sandbox_image_is_applied_planned_exported_and_cleared_by_leaving_it_out() {
    let fake = Fake::default();
    let mut dev = declared_agent("dev", "sonnet");
    dev.sandbox_image = Some("fogon-sandbox:gpu".to_owned());
    let declared = file(vec![dev], Vec::new());

    // A new agent is made with the image, and applying again plans nothing.
    apply_declared(&declared, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].sandbox_image.as_deref(),
        Some("fogon-sandbox:gpu")
    );
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported, declared.clone().canonical());

    // Changing it is a plan that names the field.
    let mut changed = declared.clone();
    changed.agents[0].sandbox_image = Some("team/img:2".to_owned());
    let planned = plan(&changed, &fake).await;
    assert_eq!(planned.changes.len(), 1, "{}", planned.render());
    assert!(
        planned.changes[0]
            .fields
            .iter()
            .any(|f| f.name == "sandbox.image"),
        "{}",
        planned.render()
    );
    apply_declared(&changed, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].sandbox_image.as_deref(),
        Some("team/img:2")
    );

    // The file is the whole agent: without the image, the machine's is used again.
    let bare = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&bare, &fake, "test").await.unwrap();
    assert_eq!(fake.0.lock().unwrap().agents[0].sandbox_image, None);
}

#[tokio::test]
async fn an_agent_with_no_image_plans_and_exports_exactly_as_before() {
    let fake = Fake::default();
    let declared = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&declared, &fake, "test").await.unwrap();
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported.agents[0].sandbox_image, None);
}

fn docs_server(tools: &[&str]) -> crate::work::domain::McpServer {
    crate::work::domain::McpServer {
        name: "docs".to_owned(),
        transport: crate::work::domain::McpTransport::Http {
            url: "https://docs.example.com/mcp".to_owned(),
        },
        secrets: vec![crate::work::domain::SecretName::new("DOCS_TOKEN").unwrap()],
        tools: tools.iter().map(|t| (*t).to_owned()).collect(),
    }
}

#[tokio::test]
async fn mcp_servers_are_applied_planned_exported_and_cleared_by_leaving_them_out() {
    let fake = Fake::default();
    let mut dev = declared_agent("dev", "sonnet");
    dev.mcp_servers = vec![docs_server(&["read"])];
    let declared = file(vec![dev], Vec::new());

    apply_declared(&declared, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].mcp_servers,
        vec![docs_server(&["read"])]
    );
    assert!(plan(&declared, &fake).await.changes.is_empty(), "a no-op");
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported, declared.clone().canonical());

    // Widening the tools is a plan that names the field and the tools, never a secret value.
    let mut changed = declared.clone();
    changed.agents[0].mcp_servers = vec![docs_server(&["read", "write"])];
    let planned = plan(&changed, &fake).await;
    assert!(
        planned.changes[0]
            .fields
            .iter()
            .any(|f| f.name == "mcp_servers"
                && f.detail.contains("tools: read,write")
                && f.detail.contains("DOCS_TOKEN")),
        "{}",
        planned.render()
    );
    apply_declared(&changed, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].mcp_servers,
        vec![docs_server(&["read", "write"])]
    );

    // The file is the whole agent: without servers, none is left.
    let bare = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&bare, &fake, "test").await.unwrap();
    assert!(fake.0.lock().unwrap().agents[0].mcp_servers.is_empty());
}

#[tokio::test]
async fn an_agent_with_no_servers_plans_and_exports_exactly_as_before() {
    let fake = Fake::default();
    let declared = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&declared, &fake, "test").await.unwrap();
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert!(exported.agents[0].mcp_servers.is_empty());
}

#[tokio::test]
async fn the_harness_is_applied_planned_exported_and_cleared_by_leaving_it_out() {
    let fake = Fake::default();
    let mut dev = declared_agent("dev", "sonnet");
    dev.harness = Some("guided".to_owned());
    let declared = file(vec![dev], Vec::new());

    apply_declared(&declared, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].harness.as_deref(),
        Some("guided")
    );
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported, declared.clone().canonical());

    let mut changed = declared.clone();
    changed.agents[0].harness = Some("lean".to_owned());
    let planned = plan(&changed, &fake).await;
    assert_eq!(planned.changes.len(), 1, "{}", planned.render());
    assert!(
        planned.changes[0]
            .fields
            .iter()
            .any(|f| f.name == "harness"),
        "{}",
        planned.render()
    );
    apply_declared(&changed, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].harness.as_deref(),
        Some("lean")
    );

    // The file is the whole agent: without a harness, the profile's (else lean) is used again.
    let bare = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&bare, &fake, "test").await.unwrap();
    assert_eq!(fake.0.lock().unwrap().agents[0].harness, None);
}

#[tokio::test]
async fn an_agent_with_no_harness_plans_and_exports_exactly_as_before() {
    let fake = Fake::default();
    let declared = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&declared, &fake, "test").await.unwrap();
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported.agents[0].harness, None);
}

fn declared_trigger(text: &str, agent: &str, project: &str) -> Trigger {
    Trigger::new(
        WorkspaceName::default(),
        TriggerName::new(text).unwrap(),
        TriggerSource::Github,
        name(agent),
        project,
        &["acme/shop".to_owned()],
        &["issues.opened".to_owned()],
        "",
        "",
        0,
    )
    .unwrap()
}

fn with_trigger() -> Declared {
    let mut declared = file(
        vec![declared_agent("dev", "sonnet")],
        vec![declared_project("shop", "SHOP", "dev", &["dev"])],
    );
    declared.triggers = vec![declared_trigger("issues", "dev", "shop")];
    declared
}

#[tokio::test]
async fn a_trigger_is_created_after_the_assignments_updated_when_it_differs_and_exported_as_written()
 {
    let fake = Fake::default();
    let declared = with_trigger();
    let planned = plan(&declared, &fake).await;
    let kinds: Vec<_> = planned.changes.iter().map(|c| c.kind).collect();
    assert_eq!(
        kinds,
        ["agent", "project", "trigger"],
        "{}",
        planned.render()
    );
    assert!(planned.render().contains("Triggers"));
    apply_declared(&declared, &fake, "test").await.unwrap();
    assert!(
        plan(&declared, &fake).await.changes.is_empty(),
        "a second apply plans nothing"
    );
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(
        exported,
        declared.clone().canonical(),
        "no creation time, no secret"
    );

    let mut changed = declared.clone();
    changed.triggers[0].events = vec!["issues.opened".to_owned(), "pull_request".to_owned()];
    let planned = plan(&changed, &fake).await;
    assert_eq!(planned.changes.len(), 1, "{}", planned.render());
    assert_eq!(planned.changes[0].action, DeclAction::Update);
    assert!(planned.changes[0].fields.iter().any(|f| f.name == "events"));
}

#[tokio::test]
async fn a_trigger_with_an_unknown_agent_or_project_or_on_an_orchestrator_without_triggers_is_blocked()
 {
    let fake = Fake::default();
    let mut declared = with_trigger();
    declared
        .triggers
        .push(declared_trigger("ghosts", "ghost", "nowhere"));
    let planned = plan(&declared, &fake).await;
    assert_eq!(planned.blockers.len(), 2, "{:?}", planned.blockers);
    assert!(apply_declared(&declared, &fake, "test").await.is_err());
    assert!(fake.writes().is_empty(), "a blocked plan writes nothing");

    let old = Fake::default();
    old.0.lock().unwrap().no_triggers = true;
    let planned = plan(&with_trigger(), &old).await;
    assert_eq!(planned.blockers, ["this orchestrator keeps no triggers"]);
    // A file with no triggers is not blocked by it: the old behavior holds.
    let plain = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    assert!(plan(&plain, &old).await.blockers.is_empty());
}

#[tokio::test]
async fn two_triggers_of_one_name_in_a_file_are_refused() {
    let mut declared = with_trigger();
    declared
        .triggers
        .push(declared_trigger("issues", "dev", "shop"));
    let error = plan_declared(&declared, &Fake::default(), "test")
        .await
        .unwrap_err();
    assert!(
        error.to_string().contains("trigger issues is listed twice"),
        "{error}"
    );
}

#[tokio::test]
async fn can_create_is_applied_planned_exported_and_cleared_by_leaving_it_out() {
    let fake = Fake::default();
    let mut dev = declared_agent("dev", "sonnet");
    dev.can_create = Some(CanCreate::Projects);
    let declared = file(vec![dev], Vec::new());

    apply_declared(&declared, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].can_create,
        Some(CanCreate::Projects)
    );
    assert!(plan(&declared, &fake).await.changes.is_empty());
    let exported = export_declared(&WorkspaceName::default(), &fake)
        .await
        .unwrap();
    assert_eq!(exported, declared.clone().canonical());

    let mut changed = declared.clone();
    changed.agents[0].can_create = Some(CanCreate::Workspace);
    let planned = plan(&changed, &fake).await;
    assert_eq!(planned.changes.len(), 1, "{}", planned.render());
    assert!(
        planned.changes[0]
            .fields
            .iter()
            .any(|f| f.name == "can_create"),
        "{}",
        planned.render()
    );
    apply_declared(&changed, &fake, "test").await.unwrap();
    assert_eq!(
        fake.0.lock().unwrap().agents[0].can_create,
        Some(CanCreate::Workspace)
    );

    // The file is the whole agent: without it the default of the agent's level applies again.
    let bare = file(vec![declared_agent("dev", "sonnet")], Vec::new());
    apply_declared(&bare, &fake, "test").await.unwrap();
    assert_eq!(fake.0.lock().unwrap().agents[0].can_create, None);
}
