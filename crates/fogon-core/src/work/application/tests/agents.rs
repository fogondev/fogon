//! Agents through the use cases (D138): what applying a project does with its agent, and the
//! rules of writing and deleting one. Runs keep working from the project's profile.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::wire::*;
use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn name(text: &str) -> AgentName {
    AgentName::new(text).expect("agent name")
}

fn team() -> WorkspaceName {
    WorkspaceName::new("team").expect("name")
}

fn agent(workspace: &WorkspaceName, text: &str) -> Agent {
    Agent::new(
        workspace.clone(),
        name(text),
        AgentProfile::new("claude-code"),
        0,
    )
}

fn default_agent_of(harness: &Harness, project: &str) -> Agent {
    let project = block_on(harness.plane.projects())
        .expect("projects")
        .into_iter()
        .find(|p| p.name == project)
        .expect("the project");
    let agent = project.default_agent.expect("a default agent");
    block_on(harness.plane.agent(&project.workspace, &agent))
        .expect("agent")
        .expect("it exists")
}

#[test]
fn applying_a_new_project_creates_its_agent_from_the_profile_and_makes_it_the_default() {
    let harness = Harness::with_profile(|p| {
        p.model = Some("opus".to_owned());
        p.effort = Some("high".to_owned());
        p.limits_minutes = Some(45);
    });
    let created = default_agent_of(&harness, "fogon");
    assert_eq!(created.name.as_str(), "fogon-agent");
    assert_eq!(created.workspace, WorkspaceName::default());
    assert_eq!(created.profile.model.as_deref(), Some("opus"));
    assert_eq!(created.profile.effort.as_deref(), Some("high"));
    assert_eq!(created.profile.limits_minutes, Some(45));
    assert!(created.instructions.is_empty() && created.template.is_none());
    assert_eq!(
        (created.created_at, created.updated_at),
        (1_000_000, 1_000_000)
    );
}

#[test]
fn the_agent_of_a_project_in_a_workspace_lives_in_that_workspace() {
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("workspace");
    let crew = Project::new(
        "crew",
        KeyPrefix::new("CREW").expect("prefix"),
        AgentProfile::new("claude-code"),
    )
    .in_workspace(team());
    block_on(harness.plane.apply_project(crew)).expect("apply");
    assert_eq!(default_agent_of(&harness, "crew").workspace, team());
    assert_eq!(
        block_on(harness.plane.agents(&team())).expect("list").len(),
        1
    );
}

#[test]
fn a_name_that_is_taken_moves_to_the_next_free_one() {
    let harness = Harness::new();
    block_on(
        harness
            .plane
            .put_agent(agent(&WorkspaceName::default(), "other-agent")),
    )
    .expect("agent");
    let other = Project::new(
        "other",
        KeyPrefix::new("OTH").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    block_on(harness.plane.apply_project(other)).expect("apply");
    assert_eq!(
        default_agent_of(&harness, "other").name.as_str(),
        "other-agent-2"
    );
}

#[test]
fn applying_the_project_again_updates_the_profile_of_its_default_agent_only() {
    let harness = Harness::new();
    let mut edited = default_agent_of(&harness, "fogon");
    edited.instructions = "Be careful.".to_owned();
    edited.skills = vec!["qa".to_owned()];
    block_on(harness.plane.put_agent(edited)).expect("edit");
    harness.clock.advance(1_000_000);

    let mut profile = AgentProfile::new("claude-code");
    profile.model = Some("sonnet".to_owned());
    profile.limits_tokens = Some(10_000);
    let again = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("prefix"),
        profile.clone(),
    );
    block_on(harness.plane.apply_project(again)).expect("re-apply");

    let agent = default_agent_of(&harness, "fogon");
    assert_eq!(
        agent.name.as_str(),
        "fogon-agent",
        "the same agent, not a new one"
    );
    assert_eq!(agent.profile, profile);
    assert_eq!(agent.instructions, "Be careful.");
    assert_eq!(agent.skills, ["qa"]);
    assert_eq!((agent.created_at, agent.updated_at), (1_000_000, 2_000_000));
    assert_eq!(
        block_on(harness.plane.agents(&WorkspaceName::default()))
            .expect("list")
            .len(),
        1
    );
}

#[test]
fn a_run_uses_the_profile_of_the_default_agent_as_the_project_applied_it() {
    // The path every project had before T2.2: the applied profile reaches the run unchanged.
    let harness = Harness::with_profile(|p| {
        p.model = Some("opus".to_owned());
        p.effort = Some("high".to_owned());
        p.limits_minutes = Some(60);
        p.limits_tokens = Some(400_000);
        p.system_prompt = Some("You are the agent.".to_owned());
        p.runtime = Some("rt".to_owned());
        p.label = Some("gpu".to_owned());
        p.retry_lost = true;
    });
    let applied = block_on(harness.plane.project_in(&WorkspaceName::default(), "fogon"))
        .expect("project")
        .profile;
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "work".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
    let claim = ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec!["gpu".to_owned()],
        talk: false,
    };
    let task = block_on(harness.plane.claim_once(&claim))
        .expect("claim")
        .expect("a task");
    assert_eq!(task.project.profile, applied);
    assert_eq!(task.agent, Some(name("fogon-agent")));
    assert_eq!(task.run.requirements, applied.requirements());
    assert_eq!(task.run.max_minutes, 60);
    assert!(task.run.retry_lost);
}

#[test]
fn writing_an_agent_stamps_it_and_keeps_its_origin() {
    let harness = Harness::new();
    let mut created = agent(&WorkspaceName::default(), "dev");
    created.template = Some("developer".to_owned());
    let stored = block_on(harness.plane.put_agent(created)).expect("create");
    assert_eq!(
        (stored.created_at, stored.updated_at),
        (1_000_000, 1_000_000)
    );
    assert_eq!(stored.template.as_deref(), Some("developer"));

    harness.clock.advance(2_000_000);
    let mut edit = agent(&WorkspaceName::default(), "dev");
    edit.instructions = "x".to_owned();
    let again = block_on(harness.plane.put_agent(edit)).expect("edit");
    assert_eq!((again.created_at, again.updated_at), (1_000_000, 3_000_000));
    assert_eq!(again.template.as_deref(), Some("developer"));
    assert_eq!(again.instructions, "x");

    let refused = block_on(harness.plane.put_agent(agent(&team(), "dev")));
    assert!(
        matches!(
            refused,
            Err(WorkError::NotFound {
                kind: "workspace",
                ..
            })
        ),
        "{refused:?}"
    );
    assert_eq!(
        block_on(harness.plane.agent(&WorkspaceName::default(), &name("dev")))
            .expect("get")
            .map(|a| a.instructions),
        Some("x".to_owned())
    );
}

#[test]
fn the_default_agent_of_a_project_cannot_be_deleted() {
    let harness = Harness::new();
    let ws = WorkspaceName::default();
    let refused = block_on(harness.plane.delete_agent(&ws, &name("fogon-agent")));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    block_on(harness.plane.put_agent(agent(&ws, "spare"))).expect("spare");
    block_on(harness.plane.delete_agent(&ws, &name("spare"))).expect("delete");
    assert!(matches!(
        block_on(harness.plane.delete_agent(&ws, &name("spare"))),
        Err(WorkError::NotFound { kind: "agent", .. })
    ));
}

#[test]
fn the_agent_wire_shape_round_trips_and_defaults_what_an_older_peer_omits() {
    let mut full = agent(&team(), "dev");
    full.instructions = "Be brief.".to_owned();
    full.profile.model = Some("opus".to_owned());
    full.profile.limits_tokens = Some(9);
    full.skills = vec!["qa".to_owned()];
    full.max_parallel_runs = Some(2);
    full.talk.enabled = true;
    full.talk_settings = TalkSettings {
        model: Some("sonnet".to_owned()),
        effort: Some("low".to_owned()),
        budget_tokens: Some(1_000),
    };
    full.template = Some("developer".to_owned());
    full.created_at = 5;
    full.updated_at = 7;
    let json = serde_json::to_value(AgentDto::from(&full)).expect("json");
    assert_eq!(json["workspace"], "team");
    assert_eq!(json["name"], "dev");
    assert_eq!(json["talk"]["enabled"], true);
    assert_eq!(json["talk"]["model"], "sonnet");
    assert_eq!(json["talk"]["effort"], "low");
    assert_eq!(json["talk"]["budget_tokens"], 1_000);
    assert_eq!(json["profile"]["model"], "opus");
    let back: AgentDto = serde_json::from_value(json).expect("dto");
    assert_eq!(Agent::try_from(back).expect("domain"), full);

    let minimal: AgentDto = serde_json::from_str(
        r#"{"workspace":"team","name":"dev","profile":{"provider":"claude-code"},
            "created_at":1,"updated_at":2}"#,
    )
    .expect("minimal");
    let minimal = Agent::try_from(minimal).expect("domain");
    assert!(minimal.instructions.is_empty() && minimal.skills.is_empty());
    assert_eq!((minimal.max_parallel_runs, minimal.template), (None, None));
    assert!(!minimal.talk.enabled);
    assert_eq!(minimal.talk_settings, TalkSettings::default());

    let mut bad = AgentDto::from(&full);
    bad.name = "Not Valid".to_owned();
    assert!(matches!(Agent::try_from(bad), Err(DomainError::Invalid(_))));
}

#[test]
fn the_project_wire_shape_carries_the_default_agent_only_when_there_is_one() {
    let plain = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    let json = serde_json::to_value(ProjectDto::from(&plain)).expect("json");
    assert!(json.get("default_agent").is_none(), "{json}");

    // An older peer sends no default agent: the project has none.
    let old = r#"{"name":"fogon","key_prefix":"FOGO","max_concurrent_runs":1,
        "profile":{"provider":"claude-code","retry_lost":false}}"#;
    let parsed =
        Project::try_from(serde_json::from_str::<ProjectDto>(old).expect("old")).expect("domain");
    assert_eq!(parsed.default_agent, None);

    let mut with = plain;
    with.default_agent = Some(name("fogon-agent"));
    let json = serde_json::to_value(ProjectDto::from(&with)).expect("json");
    assert_eq!(json["default_agent"], "fogon-agent");
    let back: ProjectDto = serde_json::from_value(json).expect("dto");
    assert_eq!(Project::try_from(back).expect("domain"), with);

    let mut bad = ProjectDto::from(&with);
    bad.default_agent = Some("Not Valid".to_owned());
    assert!(matches!(
        Project::try_from(bad),
        Err(DomainError::Invalid(_))
    ));
}

#[test]
fn a_project_name_taken_in_another_workspace_is_refused_and_makes_no_agent() {
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("workspace");
    let clash = Project::new(
        "fogon",
        KeyPrefix::new("FOGO").expect("prefix"),
        AgentProfile::new("claude-code"),
    )
    .in_workspace(team());
    let refused = block_on(harness.plane.apply_project(clash));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    assert!(
        block_on(harness.plane.agents(&team()))
            .expect("list")
            .is_empty()
    );
}

#[test]
fn a_refused_apply_leaves_no_agent_behind_and_a_retry_makes_exactly_one() {
    let harness = Harness::new();
    let taken = Project::new(
        "shop",
        KeyPrefix::new("FOGO").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    let refused = block_on(harness.plane.apply_project(taken));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    let shop = Project::new(
        "shop",
        KeyPrefix::new("SHOP").expect("prefix"),
        AgentProfile::new("claude-code"),
    );
    block_on(harness.plane.apply_project(shop)).expect("apply");
    let names: Vec<String> = block_on(harness.plane.agents(&WorkspaceName::default()))
        .expect("list")
        .into_iter()
        .map(|agent| agent.name.to_string())
        .collect();
    assert_eq!(names, ["fogon-agent", "shop-agent"]);
    assert_eq!(
        default_agent_of(&harness, "shop").name.as_str(),
        "shop-agent"
    );
}

#[test]
fn a_refused_re_apply_leaves_the_default_agent_unchanged() {
    let harness = Harness::new();
    let before = default_agent_of(&harness, "fogon");
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix it".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("ticket");
    let mut profile = AgentProfile::new("claude-code");
    profile.model = Some("opus".to_owned());
    let moved = Project::new("fogon", KeyPrefix::new("FOGN").expect("prefix"), profile);
    let refused = block_on(harness.plane.apply_project(moved));
    assert!(
        matches!(refused, Err(WorkError::Conflict(_))),
        "{refused:?}"
    );
    assert_eq!(default_agent_of(&harness, "fogon"), before);
}
