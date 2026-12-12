//! Agents made from a template (S12): the generic one by default, an unknown one refused, and an
//! edit that never changes the template.

#![allow(clippy::assert_is_empty)] // emptiness reads best as `is_empty`

use super::*;
use crate::work::domain::*;
use crate::work::testing::{Harness, block_on};

fn team() -> WorkspaceName {
    WorkspaceName::new("team").expect("name")
}

fn name(text: &str) -> AgentName {
    AgentName::new(text).expect("agent name")
}

fn harness() -> Harness {
    let harness = Harness::new();
    block_on(harness.plane.create_workspace(team())).expect("workspace");
    harness
}

#[test]
fn creating_without_a_template_uses_the_generic_one_and_copies_it() {
    let harness = harness();
    let created = block_on(harness.plane.create_agent(
        &team(),
        name("helper"),
        None,
        AgentOverrides::default(),
    ))
    .expect("create");
    let generic = harness.plane.agent_template("generic").expect("generic");
    assert_eq!(created.template.as_deref(), Some("generic"));
    assert_eq!(created.instructions, generic.instructions);
    assert!(!created.instructions.is_empty());
    assert_eq!(created.skills, generic.skills);
    assert_eq!(created.profile.provider, generic.profile.provider);
    assert_eq!(created.talk, generic.talk);
    assert_eq!(
        block_on(harness.plane.agent(&team(), &name("helper"))).expect("read"),
        Some(created)
    );
}

#[test]
fn overrides_replace_what_the_template_gives() {
    let harness = harness();
    let created = block_on(harness.plane.create_agent(
        &team(),
        name("helper"),
        Some("generic"),
        AgentOverrides {
            instructions: Some("Be terse.".to_owned()),
            skills: Some(vec!["security".to_owned()]),
            ..AgentOverrides::default()
        },
    ))
    .expect("create");
    assert_eq!(created.instructions, "Be terse.");
    assert_eq!(created.skills, vec!["security".to_owned()]);
    assert_eq!(created.template.as_deref(), Some("generic"));
}

#[test]
fn an_unknown_template_is_refused_and_creates_nothing() {
    let harness = harness();
    let error = block_on(harness.plane.create_agent(
        &team(),
        name("helper"),
        Some("nope"),
        AgentOverrides::default(),
    ))
    .expect_err("refused");
    assert!(matches!(
        error,
        WorkError::NotFound {
            kind: "template",
            ..
        }
    ));
    assert!(
        block_on(harness.plane.agents(&team()))
            .expect("list")
            .is_empty()
    );
}

#[test]
fn a_name_taken_in_the_workspace_is_refused() {
    let harness = harness();
    block_on(
        harness
            .plane
            .create_agent(&team(), name("helper"), None, AgentOverrides::default()),
    )
    .expect("first");
    let error = block_on(harness.plane.create_agent(
        &team(),
        name("helper"),
        None,
        AgentOverrides::default(),
    ))
    .expect_err("taken");
    assert!(matches!(error, WorkError::Conflict(_)));
    assert_eq!(
        block_on(harness.plane.agents(&team())).expect("list").len(),
        1
    );
}

#[test]
fn editing_an_agent_never_changes_its_template() {
    let harness = harness();
    let mut agent = block_on(harness.plane.create_agent(
        &team(),
        name("helper"),
        None,
        AgentOverrides::default(),
    ))
    .expect("create");
    agent.instructions = "Mine now.".to_owned();
    agent.profile.model = Some("opus".to_owned());
    agent.template = Some("something-else".to_owned());
    let saved = block_on(harness.plane.put_agent(agent)).expect("edit");
    assert_eq!(saved.template.as_deref(), Some("generic"));
    assert_eq!(saved.instructions, "Mine now.");
    assert_eq!(saved.profile.model.as_deref(), Some("opus"));
}

#[test]
fn the_catalog_lists_templates_by_name() {
    let harness = Harness::new();
    let names: Vec<String> = harness
        .plane
        .agent_templates()
        .into_iter()
        .map(|t| t.name)
        .collect();
    let mut sorted = names.clone();
    sorted.sort();
    assert_eq!(names, sorted);
    assert!(names.contains(&"generic".to_owned()));
}

#[test]
fn a_template_goes_on_the_wire_with_its_name_and_description_only() {
    let harness = Harness::new();
    let generic = harness.plane.agent_template("generic").expect("generic");
    let dto = super::wire::AgentTemplateDto::from(&generic);
    assert_eq!(
        serde_json::to_value(&dto).expect("json"),
        serde_json::json!({"name": "generic", "description": generic.description})
    );
}
