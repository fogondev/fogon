//! The system prompt of a run: the harness text of a project plus the tools section, as the
//! agent reads it. The snapshots live in `snapshots/`; `UPDATE_SNAPSHOTS=1` rewrites them.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code

use std::sync::Arc;

use async_trait::async_trait;

use super::*;
use crate::factory::application::base_prompt;
use crate::factory::domain::{
    AgentProfile, HarnessProfile, LanguageTag, Limits, Pace, Provider, Repo,
};
use crate::work::domain::{Author, Message, Project as WorkProject, Ticket};
use crate::work::testing::{Harness, block_on};

fn factory_project() -> crate::factory::domain::Project {
    crate::factory::domain::Project {
        name: "web".parse().unwrap(),
        repos: vec![Repo {
            url: "https://github.com/acme/web".to_owned(),
            home: true,
        }],
        agent_profile: "default".parse().unwrap(),
        done_criteria: vec!["CI is green".to_owned()],
        base_branch: "main".to_owned(),
    }
}

fn profile(harness: HarnessProfile) -> AgentProfile {
    AgentProfile {
        name: "default".parse().unwrap(),
        provider: Provider::ClaudeCode,
        runtime: "local".parse().expect("a name"),
        model: None,
        effort: None,
        harness,
        limits: Some(Limits {
            tokens: Some(400_000),
            minutes: Some(45),
        }),
        pace: Pace::default(),
    }
}

fn rendered(harness: HarnessProfile) -> RenderedHarness {
    let profile = profile(harness);
    let language = LanguageTag::parse("en").unwrap();
    RenderedHarness {
        system: base_prompt(&factory_project(), &profile, &language, &[]),
        max_tokens: profile.limits.and_then(|l| l.tokens),
    }
}

fn work_project(harness: &Harness) -> (WorkProject, Ticket) {
    let posted = block_on(harness.plane.post_message(PostMessage {
        project: "fogon".to_owned(),
        ticket: None,
        text: "Fix the login".to_owned(),
        submission_id: None,
        origin: crate::work::domain::Origin::Chat,
    }))
    .unwrap();
    let project = block_on(harness.plane.projects()).unwrap().remove(0);
    (project, posted.ticket)
}

fn source(harness: HarnessProfile) -> HarnessPromptSource {
    let mut map = std::collections::BTreeMap::new();
    map.insert("fogon".to_owned(), rendered(harness));
    HarnessPromptSource::new(Arc::new(StaticHarnessCatalog(map)))
}

fn check_snapshot(name: &str, actual: &str) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src/work/application/snapshots")
        .join(name);
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::write(&path, actual).unwrap();
    }
    let expected = std::fs::read_to_string(&path)
        .unwrap_or_else(|_| panic!("missing snapshot {name}: run with UPDATE_SNAPSHOTS=1"));
    assert_eq!(actual, expected, "snapshot {name} changed");
}

#[test]
fn the_lean_system_prompt_is_the_harness_plus_the_tools_of_the_work() {
    let harness = Harness::new();
    let (project, ticket) = work_project(&harness);
    let pack = block_on(source(HarnessProfile::Lean).pack(&ticket, &project, &[])).unwrap();
    assert_eq!(pack.max_tokens, Some(400_000));
    assert!(pack.memory.is_none());
    check_snapshot("system_lean.txt", &pack.system);
}

#[test]
fn the_guided_system_prompt_is_the_harness_plus_the_tools_of_the_work() {
    let harness = Harness::new();
    let (project, ticket) = work_project(&harness);
    let pack = block_on(source(HarnessProfile::Guided).pack(&ticket, &project, &[])).unwrap();
    check_snapshot("system_guided.txt", &pack.system);
}

#[test]
fn no_platform_text_reaches_the_agent() {
    let harness = Harness::new();
    let (project, ticket) = work_project(&harness);
    for kind in [HarnessProfile::Lean, HarnessProfile::Guided] {
        let pack = block_on(source(kind).pack(&ticket, &project, &[])).unwrap();
        for forbidden in ["CLAUDE.md", "platform skill"] {
            assert!(
                !pack
                    .system
                    .to_lowercase()
                    .contains(&forbidden.to_lowercase()),
                "{forbidden}"
            );
        }
    }
}

#[test]
fn a_project_without_a_rendered_harness_still_gets_a_prompt_that_names_its_tools() {
    let harness = Harness::new();
    let (project, ticket) = work_project(&harness);
    let empty = HarnessPromptSource::new(Arc::new(StaticHarnessCatalog::default()));
    let pack = block_on(empty.pack(&ticket, &project, &[])).unwrap();
    assert!(pack.system.contains("project \"fogon\""));
    assert!(pack.system.contains("deliver_result"));
    assert_eq!(pack.max_tokens, None);
}

#[test]
fn a_project_applied_with_its_prompt_serves_it_without_a_catalog() {
    let harness = Harness::new();
    let (mut project, ticket) = work_project(&harness);
    project.profile.system_prompt = Some("You are the agent of acme.".to_owned());
    project.profile.limits_tokens = Some(250_000);
    let empty = HarnessPromptSource::new(Arc::new(StaticHarnessCatalog::default()));
    let pack = block_on(empty.pack(&ticket, &project, &[])).unwrap();
    assert!(pack.system.starts_with("You are the agent of acme."));
    assert!(pack.system.contains("deliver_result"));
    assert_eq!(pack.max_tokens, Some(250_000));
}

#[test]
fn the_token_limit_of_the_project_reaches_the_pack_even_when_the_catalog_has_none() {
    let harness = Harness::new();
    let (mut project, ticket) = work_project(&harness);
    project.profile.limits_tokens = Some(300_000);
    let empty = HarnessPromptSource::new(Arc::new(StaticHarnessCatalog::default()));
    let pack = block_on(empty.pack(&ticket, &project, &[])).unwrap();
    assert!(pack.system.contains("project \"fogon\""));
    assert_eq!(pack.max_tokens, Some(300_000));
}

struct Packs(Result<Option<String>, WorkError>);

#[async_trait]
impl MemoryPacks for Packs {
    async fn pack(&self, _: &Ticket, _: &[Message]) -> Result<Option<String>, WorkError> {
        self.0.clone()
    }
}

#[test]
fn the_memory_pack_goes_in_the_pack_and_a_broken_memory_never_stops_the_turn() {
    let harness = Harness::new();
    let (project, ticket) = work_project(&harness);
    let message = Message {
        author: Author::Human,
        ..block_on(harness.plane.thread(&ticket.key, 0, 10))
            .unwrap()
            .remove(0)
    };
    let with = source(HarnessProfile::Lean).with_memory(Arc::new(Packs(Ok(Some(
        "the build needs node 22".to_owned(),
    )))));
    let pack = block_on(with.pack(&ticket, &project, std::slice::from_ref(&message))).unwrap();
    assert_eq!(pack.memory.as_deref(), Some("the build needs node 22"));
    let broken = source(HarnessProfile::Lean).with_memory(Arc::new(Packs(Err(
        WorkError::Unavailable("db".to_owned()),
    ))));
    let pack = block_on(broken.pack(&ticket, &project, &[message])).unwrap();
    assert!(pack.memory.is_none());
}

fn agent_of(project: &WorkProject, name: &str) -> crate::work::domain::Agent {
    crate::work::domain::Agent::new(
        project.workspace.clone(),
        crate::work::domain::AgentName::new(name).unwrap(),
        project.profile.clone(),
        0,
    )
}

#[test]
fn the_default_agent_without_instructions_or_skills_gets_the_prompt_it_always_had() {
    let harness = Harness::new();
    let (project, ticket) = work_project(&harness);
    let agent = agent_of(&project, "fogon-agent");
    let src = source(HarnessProfile::Lean);
    let before = block_on(src.pack(&ticket, &project, &[])).unwrap();
    let with_agent = block_on(src.pack_for(&ticket, &project, Some(&agent), &[])).unwrap();
    assert_eq!(with_agent, before);
    check_snapshot("system_lean.txt", &with_agent.system);
}

#[test]
fn an_agent_adds_its_instructions_and_skill_names_before_the_tools_section() {
    let harness = Harness::new();
    let (mut project, ticket) = work_project(&harness);
    project.profile.system_prompt = Some("You are the specialist.".to_owned());
    let mut agent = agent_of(&project, "reviewer");
    agent.instructions = "  Review security first.\nNever skip tests.  ".to_owned();
    agent.skills = vec!["security".to_owned(), "qa".to_owned()];
    let empty = HarnessPromptSource::new(Arc::new(StaticHarnessCatalog::default()));
    let pack = block_on(empty.pack_for(&ticket, &project, Some(&agent), &[])).unwrap();
    let system = pack.system;
    assert!(system.starts_with("You are the specialist."), "{system}");
    let instructions = system
        .find("## Instructions of the agent \"reviewer\"\n\nReview security first.\nNever skip tests.\n")
        .unwrap_or_else(|| panic!("instructions missing: {system}"));
    let skills = system
        .find("You work with these skills: security, qa.")
        .unwrap_or_else(|| panic!("skills missing: {system}"));
    let tools = system.find("## Tools of the work").expect("tools");
    assert!(instructions < skills && skills < tools, "{system}");
}

#[test]
fn the_catalog_of_a_project_speaks_for_its_default_agent_only() {
    let harness = Harness::new();
    let (mut project, ticket) = work_project(&harness);
    project.default_agent = Some(crate::work::domain::AgentName::new("fogon-agent").unwrap());
    project.profile.system_prompt = Some("You are the other one.".to_owned());
    let src = source(HarnessProfile::Lean);
    let other = agent_of(&project, "other");
    let pack = block_on(src.pack_for(&ticket, &project, Some(&other), &[])).unwrap();
    assert!(
        pack.system.starts_with("You are the other one."),
        "{}",
        pack.system
    );
    assert_eq!(
        pack.max_tokens, None,
        "its own profile's limit, not the catalog's"
    );
    let own = agent_of(&project, "fogon-agent");
    let pack = block_on(src.pack_for(&ticket, &project, Some(&own), &[])).unwrap();
    assert_eq!(pack.max_tokens, Some(400_000));
}
