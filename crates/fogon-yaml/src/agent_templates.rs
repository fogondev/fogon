//! The agent templates compiled into the binary (S12): the files of `templates/agents/`, read
//! through the [`AgentTemplates`] port. Adding a template is dropping a file there and listing it
//! in [`FILES`]; a test fails when a file of the folder is not listed.

use fogon_core::work::application::AgentTemplates;
use fogon_core::work::domain::{AgentProfile, AgentTemplate, TalkConfig};
use serde::Deserialize;

use crate::guardrails::GuardrailsYaml;

/// The embedded files: (file name, text).
pub(crate) const FILES: [(&str, &str); 1] = [(
    "generic.yaml",
    include_str!("../../../templates/agents/generic.yaml"),
)];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TemplateDto {
    name: String,
    description: String,
    instructions: String,
    #[serde(default)]
    skills: Vec<String>,
    profile: ProfileDto,
    #[serde(default)]
    talk: TalkDto,
    max_parallel_runs: Option<u32>,
    #[serde(default)]
    guardrails: GuardrailsYaml,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProfileDto {
    provider: String,
    model: Option<String>,
    effort: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct TalkDto {
    #[serde(default)]
    enabled: bool,
}

/// Reads one template file.
///
/// # Errors
/// A message when the text is not a valid template or its name is not the file's.
pub fn parse_agent_template(file: &str, text: &str) -> Result<AgentTemplate, String> {
    let dto: TemplateDto = serde_saphyr::from_str_with_options(text, crate::options())
        .map_err(|_| format!("templates/agents/{file}: unreadable"))?;
    if format!("{}.yaml", dto.name) != file {
        return Err(format!(
            "templates/agents/{file}: the name is not the file's"
        ));
    }
    if dto.description.trim().is_empty() || dto.instructions.trim().is_empty() {
        return Err(format!(
            "templates/agents/{file}: no description or instructions"
        ));
    }
    let mut profile = AgentProfile::new(&dto.profile.provider);
    profile.model = dto.profile.model;
    profile.effort = dto.profile.effort;
    Ok(AgentTemplate {
        name: dto.name,
        description: dto.description,
        instructions: dto.instructions.trim_end().to_owned(),
        skills: dto.skills,
        profile,
        talk: TalkConfig {
            enabled: dto.talk.enabled,
        },
        max_parallel_runs: dto.max_parallel_runs,
        guardrails: dto
            .guardrails
            .into_domain()
            .map_err(|error| format!("templates/agents/{file}: {error}"))?,
    })
}

/// The templates embedded in this build.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmbeddedAgentTemplates;

impl EmbeddedAgentTemplates {
    /// The names of the embedded files, as they are in `templates/agents/`.
    #[must_use]
    pub fn file_names() -> Vec<&'static str> {
        FILES.iter().map(|(name, _)| *name).collect()
    }
}

impl AgentTemplates for EmbeddedAgentTemplates {
    fn template(&self, name: &str) -> Option<AgentTemplate> {
        self.templates().into_iter().find(|t| t.name == name)
    }

    fn templates(&self) -> Vec<AgentTemplate> {
        let mut all: Vec<AgentTemplate> = FILES
            .iter()
            // The files are checked by a test, so one that does not parse is simply absent.
            .filter_map(|(file, text)| parse_agent_template(file, text).ok())
            .collect();
        all.sort_by(|a, b| a.name.cmp(&b.name));
        all
    }
}
