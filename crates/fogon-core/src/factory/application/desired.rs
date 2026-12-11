//! What a project's agent is in the orchestrator: pure functions, no I/O.

use super::skills::Skill;
use crate::factory::domain::{AgentProfile, Factory, Project, Provider};
use crate::shared::domain::Name;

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
    skills: &[Skill],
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
        instructions: super::harness::base_prompt(
            project,
            profile,
            &factory.human().language,
            skills,
        ),
        model: profile.model.clone(),
    }
}
