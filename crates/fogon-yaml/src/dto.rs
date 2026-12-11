//! The shape of `factory.yaml`, as private serde types that map 1:1 into the core's draft.

use fogon_core::factory::domain::{
    AgentProfileDraft, AllowDraft, FactoryDraft, HumanDraft, LimitsDraft, LocalRuntimeDraft,
    OrchestratorDraft, PriceDraft, ProjectAllowDraft, ProjectDraft, RepoDraft,
};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FileDto {
    #[serde(default)]
    orchestrator: OrchestratorDto,
    #[serde(default)]
    providers: Vec<ProviderDto>,
    #[serde(default)]
    pricing: BTreeMap<String, PriceDto>,
    #[serde(default)]
    allow: BTreeMap<String, Vec<AllowDto>>,
    #[serde(default)]
    agent_profiles: Vec<AgentProfileDto>,
    #[serde(default)]
    projects: Vec<ProjectDto>,
    human: Option<HumanDto>,
    memory: Option<MemoryDto>,
    attribution: Option<bool>,
    stack_commands: Option<Vec<String>>,
    telemetry: Option<bool>,
}

/// A provider: the id alone (billing `api`) or `{ id, billing }`.
#[derive(Deserialize)]
#[serde(untagged)]
enum ProviderDto {
    Short(String),
    Long(ProviderLongDto),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProviderLongDto {
    id: String,
    billing: Option<String>,
}

/// The four prices as the text of the file, so `0.1` stays exact (no `f64`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PriceDto {
    input: Option<String>,
    output: Option<String>,
    cache_read: Option<String>,
    cache_write: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MemoryDto {
    repo: String,
}

/// `orchestrator:` (D134): `mode` local (the default) or remote, the `url` of a remote one and the
/// `runtime` block of local mode. The token is never in the file.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct OrchestratorDto {
    mode: Option<String>,
    url: Option<String>,
    runtime: Option<LocalRuntimeDto>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LocalRuntimeDto {
    launcher: Option<String>,
    max_concurrent: Option<i64>,
}

/// An agent profile (D104): what runs a project's agent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentProfileDto {
    name: String,
    provider: String,
    runtime: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    harness: Option<String>,
    limits: Option<LimitsDto>,
    pace: Option<String>,
}

/// The `limits` of an agent profile (D103).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LimitsDto {
    tokens: Option<i64>,
    minutes: Option<i64>,
}

/// One entry of a project's `allow`: `{command: <program>}` or `{multica: <words>}`. The core says
/// whether it has exactly one of them.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AllowDto {
    command: Option<String>,
    multica: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectDto {
    name: String,
    repos: Vec<RepoDto>,
    agent_profile: Option<String>,
    #[serde(default)]
    done_criteria: Vec<String>,
    base_branch: Option<String>,
    key_prefix: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RepoDto {
    url: String,
    home: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HumanDto {
    language: Option<String>,
}

impl PriceDto {
    fn into_draft(self, model: String) -> PriceDraft {
        PriceDraft {
            model,
            input: self.input,
            output: self.output,
            cache_read: self.cache_read,
            cache_write: self.cache_write,
        }
    }
}

impl ProjectDto {
    pub(crate) fn into_draft(self) -> ProjectDraft {
        ProjectDraft {
            name: self.name,
            repos: self
                .repos
                .into_iter()
                .map(|repo| RepoDraft {
                    url: repo.url,
                    home: repo.home,
                })
                .collect(),
            agent_profile: self.agent_profile,
            done_criteria: self.done_criteria,
            base_branch: self.base_branch,
            key_prefix: self.key_prefix,
        }
    }
}

/// `.fogon/project.yaml`: the fields of one `projects[]` entry of `factory.yaml` and the schema.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectFileDto {
    pub(crate) schema: u32,
    name: String,
    repos: Vec<RepoDto>,
    agent_profile: Option<String>,
    #[serde(default)]
    done_criteria: Vec<String>,
    base_branch: Option<String>,
    key_prefix: Option<String>,
}

impl ProjectFileDto {
    pub(crate) fn into_draft(self) -> ProjectDraft {
        ProjectDto {
            name: self.name,
            repos: self.repos,
            agent_profile: self.agent_profile,
            done_criteria: self.done_criteria,
            base_branch: self.base_branch,
            key_prefix: self.key_prefix,
        }
        .into_draft()
    }
}

/// `~/.fogon/folders.yaml`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FoldersFileDto {
    pub(crate) schema: u32,
    #[serde(default)]
    pub(crate) folders: Vec<FolderEntryDto>,
}

/// One opened folder: its path, or its path and the project name recorded when it was opened.
#[derive(Deserialize)]
#[serde(untagged)]
pub(crate) enum FolderEntryDto {
    Path(String),
    Named(NamedFolderDto),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NamedFolderDto {
    pub(crate) path: String,
    #[serde(default)]
    pub(crate) name: Option<String>,
}

impl FileDto {
    #[allow(clippy::too_many_lines)] // one flat mapping of the file
    pub(crate) fn into_draft(self) -> FactoryDraft {
        FactoryDraft {
            orchestrator: OrchestratorDraft {
                mode: self.orchestrator.mode,
                url: self.orchestrator.url,
                runtime: self.orchestrator.runtime.map(|runtime| LocalRuntimeDraft {
                    launcher: runtime.launcher,
                    max_concurrent: runtime.max_concurrent,
                }),
            },
            providers: self
                .providers
                .iter()
                .map(|p| match p {
                    ProviderDto::Short(id) => id.clone(),
                    ProviderDto::Long(long) => long.id.clone(),
                })
                .collect(),
            provider_billing: self
                .providers
                .into_iter()
                .map(|p| match p {
                    ProviderDto::Short(_) => None,
                    ProviderDto::Long(long) => long.billing,
                })
                .collect(),
            pricing: self
                .pricing
                .into_iter()
                .map(|(model, price)| price.into_draft(model))
                .collect(),
            allow: self
                .allow
                .into_iter()
                .map(|(project, rules)| ProjectAllowDraft {
                    project,
                    rules: rules
                        .into_iter()
                        .map(|entry| AllowDraft {
                            command: entry.command,
                            multica: entry.multica,
                        })
                        .collect(),
                })
                .collect(),
            agent_profiles: self
                .agent_profiles
                .into_iter()
                .map(|profile| AgentProfileDraft {
                    name: profile.name,
                    provider: profile.provider,
                    runtime: profile.runtime,
                    model: profile.model,
                    effort: profile.effort,
                    harness: profile.harness,
                    limits: profile.limits.map(|limits| LimitsDraft {
                        tokens: limits.tokens,
                        minutes: limits.minutes,
                    }),
                    pace: profile.pace,
                })
                .collect(),
            projects: self
                .projects
                .into_iter()
                .map(ProjectDto::into_draft)
                .collect(),
            human: self.human.map(|human| HumanDraft {
                language: human.language,
            }),
            memory_repo: self.memory.map(|memory| memory.repo),
            attribution: self.attribution,
            stack_commands: self.stack_commands,
            telemetry: self.telemetry,
        }
    }
}
