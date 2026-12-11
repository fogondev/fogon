//! What `factory.yaml` and the brigade pack mean in the orchestrator: pure functions, no I/O.

use std::fmt::Write as _;

use super::pack::{BrigadePack, PackError, TemplateStep, WorkflowTemplate};
use super::sync_port::NewStatus;
use crate::factory::domain::{Agent, AgentProfile, Factory, Level, Project, Provider, Role};
use crate::shared::domain::Name;

/// What an agent of `factory.yaml` is in the orchestrator, before its runtime is resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredAgent {
    /// Fogón name.
    pub name: Name,
    /// Name in the orchestrator (`display_name`, else the agent name).
    pub display_name: String,
    /// Role.
    pub role: Role,
    /// Provider.
    pub provider: Provider,
    /// Runtime name in `factory.yaml`.
    pub runtime: Name,
    /// Description of the role.
    pub description: String,
    /// `ROLE.md` verbatim, plus the personality block when it applies.
    pub instructions: String,
    /// The model of the role (`defaults.model` of its `ROLE.md`); none leaves the agent's own.
    pub model: Option<String>,
}

/// The personality block of an agent, when it has a personality or a knob other than `medium`.
#[must_use]
pub fn personality_block(agent: &Agent) -> Option<String> {
    let default_knobs = [agent.autonomy, agent.verbosity, agent.strictness]
        .iter()
        .all(|level| *level == Level::Medium);
    if agent.personality.is_none() && default_knobs {
        return None;
    }
    let mut block = String::from("\n\n## Personality (from factory.yaml)\n\n");
    if let Some(personality) = &agent.personality {
        block.push_str(personality);
        block.push_str("\n\n");
    }
    let _ = write!(
        block,
        "- Autonomy: {}\n- Verbosity: {}\n- Strictness: {}\n",
        agent.autonomy.id(),
        agent.verbosity.id(),
        agent.strictness.id()
    );
    Some(block)
}

/// The desired state of one agent.
///
/// # Errors
/// [`PackError`] when the role document cannot be read.
pub fn desired_agent(agent: &Agent, pack: &dyn BrigadePack) -> Result<DesiredAgent, PackError> {
    let doc = pack.role(agent.role)?;
    let mut instructions = doc.instructions;
    if let Some(block) = personality_block(agent) {
        instructions.push_str(&block);
    }
    Ok(DesiredAgent {
        name: agent.name.clone(),
        display_name: agent
            .display_name
            .clone()
            .unwrap_or_else(|| agent.name.to_string()),
        role: agent.role,
        provider: agent.provider,
        runtime: agent.runtime.clone(),
        description: doc.description,
        instructions,
        model: doc.model,
    })
}

/// One step of a workflow, with its handler as a Fogón agent name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredStep {
    /// Status key.
    pub status_key: String,
    /// The agent that handles the step.
    pub handler: Option<Name>,
    /// Instructions (preamble included), empty without a handler.
    pub instructions: String,
    /// Next status key.
    pub next_status_key: Option<String>,
    /// Back status key.
    pub back_status_key: Option<String>,
}

/// The workflow of a project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredWorkflow {
    /// `<template name> (<project>)`.
    pub name: String,
    /// Description.
    pub description: String,
    /// Steps, in template order.
    pub steps: Vec<DesiredStep>,
}

/// Replaces `{project}`, `{project_repo}`, `{memory_repo}` and `{human_language}` in one pass, so
/// a value that looks like a placeholder is never expanded again.
#[must_use]
pub fn render_preamble(
    template: &str,
    project: &str,
    project_repo: &str,
    memory_repo: &str,
    human_language: &str,
) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(start) = rest.find('{') {
        out.push_str(&rest[..start]);
        let tail = &rest[start..];
        let replacement = [
            ("{project}", project),
            ("{project_repo}", project_repo),
            ("{memory_repo}", memory_repo),
            ("{human_language}", human_language),
        ]
        .into_iter()
        .find(|(placeholder, _)| tail.starts_with(placeholder));
        if let Some((placeholder, value)) = replacement {
            out.push_str(value);
            rest = &tail[placeholder.len()..];
        } else {
            out.push('{');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// The placeholders a preamble uses, in order of appearance (`{name}` with `name` made of
/// lowercase letters and `_`).
#[must_use]
pub fn placeholders(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('{') {
        let tail = &rest[start + 1..];
        match tail.find('}') {
            Some(end)
                if tail[..end]
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b == b'_') =>
            {
                found.push(tail[..end].to_owned());
                rest = &tail[end + 1..];
            }
            _ => rest = tail,
        }
    }
    found
}

/// The blocker for a team that has `found` agents for `role` instead of one. The QA role (D53) says
/// what to add, because a factory written before it has no such agent.
fn team_blocker(project: &Project, role: Role, found: usize) -> String {
    let hint = match role {
        Role::Qa => "; add an agent with role: qa to agents and to this project's team (D53)",
        Role::CiGate => {
            "; add an agent with role: ci-gate to agents and to this project's team, or set integration_gate: devops (D76)"
        }
        _ => "",
    };
    format!(
        "project {}: the workflow needs exactly one {} in the team (found {found}){hint}",
        project.name,
        role.id()
    )
}

/// Renders the workflow of `project`. `Err` holds the blocker message when the team does not have
/// exactly one agent for each role that handles a step.
///
/// # Errors
/// The blocker, as a message.
pub fn desired_workflow(
    template: &WorkflowTemplate,
    factory: &Factory,
    project: &Project,
    memory_repo: &str,
) -> Result<DesiredWorkflow, String> {
    let rendered: Vec<&TemplateStep> = template
        .steps
        .iter()
        .filter(|step| {
            step.when_gate
                .is_none_or(|gate| gate == project.integration_gate)
        })
        .collect();
    let mut roles: Vec<Role> = Vec::new();
    for step in &rendered {
        if let Some(role) = step.handler
            && !roles.contains(&role)
        {
            roles.push(role);
        }
    }
    let mut blockers = Vec::new();
    let mut handlers: Vec<(Role, Name)> = Vec::new();
    for role in roles {
        let team: Vec<&Agent> = project
            .team
            .iter()
            .filter_map(|member| factory.agents().iter().find(|agent| &agent.name == member))
            .filter(|agent| agent.role == role)
            .collect();
        if let [one] = team.as_slice() {
            handlers.push((role, one.name.clone()));
        } else {
            blockers.push(team_blocker(project, role, team.len()));
        }
    }
    if !blockers.is_empty() {
        return Err(blockers.join("\n"));
    }
    let home = project
        .repos
        .iter()
        .find(|repo| repo.home)
        .map_or("", |repo| repo.url.as_str());
    let preamble = render_preamble(
        &template.preamble,
        project.name.as_str(),
        home,
        memory_repo,
        &factory.human().language.english_name(),
    );
    let steps = rendered
        .into_iter()
        .map(|step| {
            let handler = step.handler.and_then(|role| {
                handlers
                    .iter()
                    .find(|(candidate, _)| *candidate == role)
                    .map(|(_, name)| name.clone())
            });
            let instructions = if handler.is_some() {
                format!("{preamble}\n\n{}", step.instructions)
            } else {
                String::new()
            };
            DesiredStep {
                status_key: step.status_key.clone(),
                handler,
                instructions,
                next_status_key: step.next_status_key.clone(),
                back_status_key: step.back_status_key.clone(),
            }
        })
        .collect();
    Ok(DesiredWorkflow {
        name: format!("{} ({})", template.name, project.name),
        description: format!(
            "Gates of the Fogón brigade (D31) for project {}. Managed by fogon sync: edit factory.yaml, not this workflow.",
            project.name
        ),
        steps,
    })
}

/// The status sync creates for a missing key: `spec_ready` → `Spec ready`, category `started`.
#[must_use]
pub fn new_status(key: &str) -> NewStatus {
    let spaced = key.replace('_', " ");
    let mut chars = spaced.chars();
    let name = chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect::<String>()
    });
    NewStatus {
        key: key.to_owned(),
        name,
        category: "started".to_owned(),
        color: "#3b82f6".to_owned(),
    }
}

/// What the one agent of a project is in the orchestrator, before its runtime is resolved (D105).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesiredProjectAgent {
    /// Fogón name: the project's.
    pub name: Name,
    /// The project it works on.
    pub project: Name,
    /// Name in the orchestrator: the project's.
    pub display_name: String,
    /// Provider.
    pub provider: Provider,
    /// Runtime name in `factory.yaml`.
    pub runtime: Name,
    /// What the agent is.
    pub description: String,
    /// The base harness prompt.
    pub instructions: String,
    /// The model of the profile; none leaves the agent's own.
    pub model: Option<String>,
}

/// The desired state of the agent of `project`, run by `profile`.
#[must_use]
pub fn desired_project_agent(
    factory: &Factory,
    project: &Project,
    profile: &AgentProfile,
) -> DesiredProjectAgent {
    DesiredProjectAgent {
        name: project.name.clone(),
        project: project.name.clone(),
        display_name: project.name.to_string(),
        provider: profile.provider,
        runtime: profile.runtime.clone(),
        description: format!(
            "Agent of project {}. Managed by fogon sync: edit factory.yaml, not this agent.",
            project.name
        ),
        instructions: super::harness::base_prompt(project, profile, &factory.human().language),
        model: profile.model.clone(),
    }
}
