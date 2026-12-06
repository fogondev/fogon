//! The shape of `factory.yaml`, as private serde types that map 1:1 into the core's draft.

use fogon_core::factory::domain::{
    AgentDraft, FactoryDraft, HumanDraft, OrchestratorDraft, ProjectDraft, RepoDraft, RuntimeDraft,
};
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileDto {
    orchestrator: OrchestratorDto,
    #[serde(default)]
    providers: Vec<String>,
    #[serde(default)]
    runtimes: Vec<RuntimeDto>,
    #[serde(default)]
    agents: Vec<AgentDto>,
    #[serde(default)]
    projects: Vec<ProjectDto>,
    human: Option<HumanDto>,
    memory: Option<MemoryDto>,
    attribution: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemoryDto {
    repo: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OrchestratorDto {
    #[serde(rename = "type")]
    kind: String,
    url: String,
    token: String,
    workspace: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RuntimeDto {
    name: String,
    #[serde(rename = "type")]
    kind: Option<String>,
    machine: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentDto {
    name: String,
    display_name: Option<String>,
    role: String,
    provider: String,
    runtime: String,
    personality: Option<String>,
    autonomy: Option<String>,
    verbosity: Option<String>,
    strictness: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectDto {
    name: String,
    repos: Vec<RepoDto>,
    #[serde(default)]
    team: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RepoDto {
    url: String,
    home: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HumanDto {
    language: Option<String>,
}

impl FileDto {
    pub(crate) fn into_draft(self) -> FactoryDraft {
        FactoryDraft {
            orchestrator: OrchestratorDraft {
                kind: self.orchestrator.kind,
                url: self.orchestrator.url,
                token: self.orchestrator.token,
                workspace: self.orchestrator.workspace,
            },
            providers: self.providers,
            runtimes: self
                .runtimes
                .into_iter()
                .map(|runtime| RuntimeDraft {
                    name: runtime.name,
                    kind: runtime.kind,
                    machine: runtime.machine,
                })
                .collect(),
            agents: self
                .agents
                .into_iter()
                .map(|agent| AgentDraft {
                    name: agent.name,
                    display_name: agent.display_name,
                    role: agent.role,
                    provider: agent.provider,
                    runtime: agent.runtime,
                    personality: agent.personality,
                    autonomy: agent.autonomy,
                    verbosity: agent.verbosity,
                    strictness: agent.strictness,
                })
                .collect(),
            projects: self
                .projects
                .into_iter()
                .map(|project| ProjectDraft {
                    name: project.name,
                    repos: project
                        .repos
                        .into_iter()
                        .map(|repo| RepoDraft {
                            url: repo.url,
                            home: repo.home,
                        })
                        .collect(),
                    team: project.team,
                })
                .collect(),
            human: self.human.map(|human| HumanDraft {
                language: human.language,
            }),
            memory_repo: self.memory.map(|memory| memory.repo),
            attribution: self.attribution,
        }
    }
}
