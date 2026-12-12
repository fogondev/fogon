//! Guardrails through the use cases (S8, T4.1): they are validated where they are written, the
//! project's layer and the agent's merge at the claim, the run carries the result, and the
//! ceilings reach the limits the runtime already enforces.

use super::wire::*;
use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn claim_request() -> ClaimRequest {
    ClaimRequest {
        runtime: "rt".to_owned(),
        free_slots: 1,
        providers: vec!["claude-code".to_owned()],
        labels: vec![],
        talk: false,
    }
}

fn post(harness: &Harness) {
    block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Do it".to_owned(),
        submission_id: None,
        origin: Origin::Chat,
    }))
    .expect("post");
}

fn project_of(harness: &Harness) -> Project {
    block_on(harness.plane.projects())
        .expect("projects")
        .into_iter()
        .next()
        .expect("the project")
}

fn agent_of(harness: &Harness) -> Agent {
    let project = project_of(harness);
    block_on(harness.plane.agent(
        &project.workspace,
        &project.default_agent.expect("a default agent"),
    ))
    .expect("agent")
    .expect("exists")
}

fn set_project(harness: &Harness, edit: impl FnOnce(&mut Guardrails)) {
    let mut project = project_of(harness);
    edit(&mut project.guardrails);
    block_on(harness.plane.apply_project(project)).expect("apply");
}

fn set_agent(harness: &Harness, edit: impl FnOnce(&mut Guardrails)) {
    let mut agent = agent_of(harness);
    edit(&mut agent.guardrails);
    block_on(harness.plane.put_agent(agent)).expect("put");
}

fn command(text: &str) -> CommandPattern {
    CommandPattern::new(text).expect("pattern")
}

#[test]
fn a_run_without_guardrails_carries_none_and_keeps_its_limits() {
    let harness = Harness::with_profile(|p| {
        p.limits_minutes = Some(45);
        p.limits_tokens = Some(7_000);
    });
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("task");
    assert!(task.guardrails.is_empty());
    assert_eq!(task.run.max_minutes, 45);
    assert_eq!(task.project.profile.limits_tokens, Some(7_000));
    assert_eq!(
        task.prompt.max_tokens, None,
        "the prompt source owns it, and the double has none"
    );
}

#[test]
fn a_claim_carries_the_project_and_agent_guardrails_merged() {
    let harness = Harness::new();
    set_project(&harness, |g| {
        g.commands.deny = vec![command("git push --force")];
        g.commands.allow = vec![command("git")];
        g.network.allow = vec![HostPattern::new("github.com").expect("host")];
    });
    set_agent(&harness, |g| {
        g.commands.deny = vec![command("npm publish")];
        g.commands.allow = vec![command("cargo")];
        g.network.allow = vec![HostPattern::new("*.crates.io").expect("host")];
    });
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("task");
    assert_eq!(
        task.guardrails,
        Guardrails::layered(
            &project_of(&harness).guardrails,
            &agent_of(&harness).guardrails
        )
    );
    let names = |list: &[CommandPattern]| {
        list.iter()
            .map(|p| p.as_str().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(&task.guardrails.commands.deny),
        ["git push --force", "npm publish"]
    );
    assert_eq!(names(&task.guardrails.commands.allow), ["cargo", "git"]);
    assert_eq!(task.guardrails.network.allow.len(), 2);
    assert!(
        !task.guardrails.command_allowed("npm publish"),
        "a deny of the agent binds"
    );
    assert!(
        !task.guardrails.command_allowed("git push --force"),
        "a deny of the project binds"
    );
    // And it crosses the wire as it is.
    let again = RunTask::try_from(TaskDto::from(&task)).expect("task");
    assert_eq!(again.guardrails, task.guardrails);
}

#[test]
fn the_guardrail_ceilings_lower_the_limits_of_the_run() {
    let harness = Harness::with_profile(|p| {
        p.limits_minutes = Some(120);
        p.limits_tokens = Some(900_000);
    });
    set_project(&harness, |g| g.limits.minutes = Some(30));
    set_agent(&harness, |g| g.limits.tokens = Some(50_000));
    post(&harness);
    let queued = block_on(harness.plane.runs(&"FOGO-1".parse().expect("key"))).expect("runs");
    assert_eq!(
        queued[0].max_minutes, 30,
        "the run is queued with the stricter minutes"
    );
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("task");
    assert_eq!(task.run.max_minutes, 30);
    assert_eq!(task.prompt.max_tokens, Some(50_000));
    assert_eq!(task.project.profile.limits_minutes, Some(30));
    assert_eq!(task.project.profile.limits_tokens, Some(50_000));
}

#[test]
fn a_ceiling_never_raises_a_limit() {
    let harness = Harness::with_profile(|p| {
        p.limits_minutes = Some(20);
        p.limits_tokens = Some(1_000);
    });
    set_project(&harness, |g| {
        g.limits.minutes = Some(600);
        g.limits.tokens = Some(9_999_999);
    });
    post(&harness);
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("task");
    assert_eq!(task.run.max_minutes, 20);
    assert_eq!(task.project.profile.limits_minutes, Some(20));
    assert_eq!(
        task.project.profile.limits_tokens,
        Some(1_000),
        "the profile's own limit is the stricter one, and the prompt source reads it from here"
    );
}

#[test]
fn a_ceiling_set_after_the_run_was_queued_still_binds_at_the_claim() {
    let harness = Harness::new();
    post(&harness);
    set_project(&harness, |g| g.limits.minutes = Some(15));
    let task = block_on(harness.plane.claim_once(&claim_request()))
        .expect("claim")
        .expect("task");
    assert_eq!(task.run.max_minutes, 15);
}

#[test]
fn guardrails_that_are_not_valid_are_refused_and_nothing_is_written() {
    let harness = Harness::new();
    let mut project = project_of(&harness);
    project.guardrails.limits.minutes = Some(0);
    let error = block_on(harness.plane.apply_project(project)).expect_err("refused");
    assert!(
        error.to_string().contains("guardrails.limits.minutes"),
        "{error}"
    );
    assert!(project_of(&harness).guardrails.is_empty());

    let mut agent = agent_of(&harness);
    agent.guardrails.pr.max_lines = Some(0);
    let error = block_on(harness.plane.put_agent(agent)).expect_err("refused");
    assert!(
        error.to_string().contains("guardrails.pr.max_lines"),
        "{error}"
    );
    assert!(agent_of(&harness).guardrails.is_empty());
}

#[test]
fn a_new_agent_takes_the_template_guardrails_unless_it_brings_its_own() {
    let mut denied = Guardrails::default();
    denied.commands.deny = vec![command("rm -rf")];
    let mut template = crate::work::testing::StaticAgentTemplates::generic().templates();
    template[0].guardrails = denied.clone();
    let harness = Harness::new();
    let plane = harness.plane.clone().with_templates(std::sync::Arc::new(
        crate::work::testing::StaticAgentTemplates::new(template),
    ));
    let name = AgentName::new("careful").expect("name");
    let from_template = block_on(plane.create_agent(
        &WorkspaceName::default(),
        name,
        None,
        AgentOverrides::default(),
    ))
    .expect("create");
    assert_eq!(from_template.guardrails, denied);

    let mut own = Guardrails::default();
    own.network.allow = vec![HostPattern::new("example.com").expect("host")];
    let overridden = block_on(plane.create_agent(
        &WorkspaceName::default(),
        AgentName::new("own").expect("name"),
        None,
        AgentOverrides {
            guardrails: Some(own.clone()),
            ..AgentOverrides::default()
        },
    ))
    .expect("create");
    assert_eq!(
        overridden.guardrails, own,
        "an override replaces the template's"
    );
}

#[test]
fn guardrails_cross_the_wire_validated() {
    let mut g = Guardrails::default();
    g.commands.deny = vec![command("rm -rf")];
    g.limits.tokens = Some(10);
    g.pr.max_lines = Some(300);
    let dto = GuardrailsDto::from(&g);
    assert_eq!(Guardrails::try_from(dto.clone()).expect("valid"), g);
    assert!(GuardrailsDto::default().is_empty());
    assert!(!dto.is_empty());

    let mut bad = dto;
    bad.network.allow = vec!["ok.example.com".to_owned(), "http://x.test".to_owned()];
    let error = Guardrails::try_from(bad).expect_err("bad host").to_string();
    assert!(error.contains("guardrails.network.allow[1]"), "{error}");
    assert!(error.contains("http://x.test"), "{error}");
}
