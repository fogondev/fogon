//! The projects and agents the daemon's readers and the CLI's installs see (S2, T2.4e): what the orchestrator holds,
//! joined with what only the machine and the repo know.
//!
//! The orchestrator is the source of truth for a project's name, repositories, agent and default
//! agent. `.fogon/project.yaml` (through the loaded factory) still gives `base_branch` and
//! `done_criteria`, and `factory.yaml` the machine config (profiles' names and limits, prices,
//! launcher). A project the orchestrator holds and no file lists (created through the API, the
//! app or `fogon apply`) has the default base branch and no done criteria.
//!
//! `fogond` keeps one [`ProjectsView`] and replaces it when the orchestrator's projects change;
//! `fogon permissions install` builds one to install the policy of every project the orchestrator holds.

use crate::factory::domain::{Factory, Limits, Project as FactoryProject};
use crate::shared::domain::Name;
use crate::work::domain::Project;

use super::install_port::ProjectAgent;

/// The base branch of a project nobody told otherwise.
const DEFAULT_BASE: &str = "develop";

/// One project as the readers see it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewProject {
    /// Its name.
    pub name: Name,
    /// Repositories: URL and whether it is the home one.
    pub repos: Vec<(String, bool)>,
    /// The provider id of the project's agent (`claude-code`).
    pub provider: String,
    /// The model, when the project's profile names one.
    pub model: Option<String>,
    /// The reasoning effort, when the profile names one.
    pub effort: Option<String>,
    /// The limits of a run.
    pub limits: Option<Limits>,
    /// The agent the project's chat talks to: its default agent, else the project's own (D105).
    pub agent: String,
    /// The factory's profile name when `factory.yaml` lists the project (legacy).
    pub profile: Option<String>,
    /// The branch pull requests target.
    pub base_branch: String,
    /// What "done" means unless a task says otherwise.
    pub done_criteria: Vec<String>,
}

impl ViewProject {
    fn of_factory(factory: &Factory, project: &FactoryProject) -> Self {
        let profile = factory.profile_of(project);
        Self {
            name: project.name.clone(),
            repos: project
                .repos
                .iter()
                .map(|repo| (repo.url.clone(), repo.home))
                .collect(),
            provider: profile.map_or_else(
                || "claude-code".to_owned(),
                |profile| profile.provider.id().to_owned(),
            ),
            model: profile.and_then(|profile| profile.model.clone()),
            effort: profile
                .and_then(|profile| profile.effort)
                .map(|level| level.id().to_owned()),
            limits: profile.and_then(|profile| profile.limits),
            agent: project.name.as_str().to_owned(),
            profile: Some(project.agent_profile.as_str().to_owned()),
            base_branch: project.base_branch.clone(),
            done_criteria: project.done_criteria.clone(),
        }
    }

    fn of_orchestrator(held: &Project, name: Name, factory: &Factory) -> Self {
        let file = factory
            .projects()
            .iter()
            .find(|project| project.name == name);
        let limits = file
            .and_then(|project| factory.profile_of(project))
            .and_then(|profile| profile.limits)
            .or_else(|| {
                let (tokens, minutes) = (
                    held.profile.limits_tokens,
                    held.profile.limits_minutes.map(u64::from),
                );
                (tokens.is_some() || minutes.is_some()).then_some(Limits { tokens, minutes })
            });
        Self {
            repos: held
                .repos
                .iter()
                .map(|repo| (repo.url.clone(), repo.home))
                .collect(),
            provider: held.profile.provider.clone(),
            model: held.profile.model.clone(),
            effort: held.profile.effort.clone(),
            limits,
            agent: held.default_agent.as_ref().map_or_else(
                || name.as_str().to_owned(),
                |agent| agent.as_str().to_owned(),
            ),
            profile: file.map(|project| project.agent_profile.as_str().to_owned()),
            base_branch: file.map_or_else(|| DEFAULT_BASE.to_owned(), |p| p.base_branch.clone()),
            done_criteria: file.map_or_default(|p| p.done_criteria.clone()),
            name,
        }
    }

    /// The home repository's URL, else the first, else nothing.
    #[must_use]
    pub fn home_repo(&self) -> String {
        self.repos
            .iter()
            .find(|(_, home)| *home)
            .or_else(|| self.repos.first())
            .map_or_else(String::new, |(url, _)| url.clone())
    }
}

/// The projects of the orchestrator, in the order the readers list them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProjectsView {
    /// The projects.
    pub projects: Vec<ViewProject>,
}

impl ProjectsView {
    /// The projects `factory.yaml` and the opened folders list, before the orchestrator has been
    /// read (the daemon applies them to it as it starts).
    #[must_use]
    pub fn of_factory(factory: &Factory) -> Self {
        Self {
            projects: factory
                .projects()
                .iter()
                .map(|project| ViewProject::of_factory(factory, project))
                .collect(),
        }
    }

    /// What the orchestrator holds: the projects the files list first, in their order, then the
    /// others as the orchestrator gives them.
    #[must_use]
    pub fn of_orchestrator(held: &[Project], factory: &Factory) -> Self {
        let mut projects: Vec<ViewProject> = Vec::new();
        let listed = factory
            .projects()
            .iter()
            .map(|project| project.name.as_str());
        let others = held
            .iter()
            .map(|project| project.name.as_str())
            .filter(|name| !factory.projects().iter().any(|p| p.name.as_str() == *name));
        for name in listed.chain(others) {
            let Some(project) = held.iter().find(|project| project.name == name) else {
                continue;
            };
            let Ok(parsed) = name.parse::<Name>() else {
                continue;
            };
            projects.push(ViewProject::of_orchestrator(project, parsed, factory));
        }
        Self { projects }
    }

    /// Each project with the name of the agent its chat talks to (D105).
    #[must_use]
    pub fn chat_roster(&self) -> Vec<(String, Option<String>)> {
        self.projects
            .iter()
            .map(|project| {
                (
                    project.name.as_str().to_owned(),
                    Some(project.agent.clone()),
                )
            })
            .collect()
    }

    /// The agent of each project in an install: the station is the project's name, its home
    /// repositories and the limits of its profile.
    #[must_use]
    pub fn stations(&self) -> Vec<ProjectAgent> {
        self.projects
            .iter()
            .map(|project| ProjectAgent {
                station: project.name.as_str().to_owned(),
                repos: project
                    .repos
                    .iter()
                    .filter(|(_, home)| *home)
                    .map(|(url, _)| url.clone())
                    .collect(),
                limits: project.limits,
            })
            .collect()
    }
}
