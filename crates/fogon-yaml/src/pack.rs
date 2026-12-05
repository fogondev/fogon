//! The brigade pack compiled into the binary (D46): the five `ROLE.md` documents and the workflow
//! template, read through the [`BrigadePack`] port.
//!
//! The files are `include_str!`ed, so the brigade a build runs is the brigade merged when it was
//! built, not whatever sits in the working tree where sync runs.

use fogon_core::factory::application::{
    BrigadePack, PackError, RoleDoc, TemplateStep, WorkflowTemplate,
};
use fogon_core::factory::domain::Role;
use serde::Deserialize;

const CHIEF_OF_STAFF: &str = include_str!("../../../roles/chief-of-staff/ROLE.md");
const ARCHITECT: &str = include_str!("../../../roles/architect/ROLE.md");
const DEVELOPER: &str = include_str!("../../../roles/developer/ROLE.md");
const DEVOPS: &str = include_str!("../../../roles/devops/ROLE.md");
const CISO: &str = include_str!("../../../roles/ciso/ROLE.md");
const WORKFLOW: &str = include_str!("../../../templates/workflow/brigade.json");

/// The pack embedded in this build.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmbeddedBrigadePack;

#[derive(Deserialize)]
struct FrontMatter {
    id: String,
    description: String,
}

#[derive(Deserialize)]
struct TemplateDto {
    name: String,
    description: String,
    preamble: String,
    steps: Vec<StepDto>,
}

#[derive(Deserialize)]
struct StepDto {
    status_key: String,
    handler: Option<String>,
    instructions: Option<String>,
    next_status_key: Option<String>,
    back_status_key: Option<String>,
}

fn invalid(what: &str) -> PackError {
    PackError::Invalid(what.to_owned())
}

fn text_of(role: Role) -> &'static str {
    match role {
        Role::ChiefOfStaff => CHIEF_OF_STAFF,
        Role::Architect => ARCHITECT,
        Role::Developer => DEVELOPER,
        Role::DevOps => DEVOPS,
        Role::Ciso => CISO,
    }
}

/// The YAML between the first two `---` lines.
fn front_matter(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("---\n")?;
    let end = rest.find("\n---\n")?;
    Some(&rest[..=end])
}

impl BrigadePack for EmbeddedBrigadePack {
    fn role(&self, role: Role) -> Result<RoleDoc, PackError> {
        let text = text_of(role);
        let yaml = front_matter(text)
            .ok_or_else(|| invalid(&format!("roles/{}/ROLE.md has no front matter", role.id())))?;
        let front: FrontMatter = serde_saphyr::from_str_with_options(yaml, crate::options())
            .map_err(|_| {
                invalid(&format!(
                    "roles/{}/ROLE.md: unreadable front matter",
                    role.id()
                ))
            })?;
        if front.id != role.id() {
            return Err(invalid(&format!(
                "roles/{}/ROLE.md: the front matter id is not {}",
                role.id(),
                role.id()
            )));
        }
        if front.description.trim().is_empty() {
            return Err(invalid(&format!(
                "roles/{}/ROLE.md: the description is empty",
                role.id()
            )));
        }
        Ok(RoleDoc {
            description: front.description,
            instructions: text.to_owned(),
        })
    }

    fn workflow_template(&self) -> Result<WorkflowTemplate, PackError> {
        // JSON is a subset of YAML 1.2: the same parser reads it, so no JSON library is added.
        let dto: TemplateDto = serde_saphyr::from_str_with_options(WORKFLOW, crate::options())
            .map_err(|_| invalid("templates/workflow/brigade.json: unreadable"))?;
        let mut steps: Vec<TemplateStep> = Vec::new();
        for step in dto.steps {
            if steps.iter().any(|seen| seen.status_key == step.status_key) {
                return Err(invalid("brigade.json: a status key is used twice"));
            }
            let handler =
                match step.handler.as_deref() {
                    None => None,
                    Some(id) => Some(Role::parse(id).ok_or_else(|| {
                        invalid("brigade.json: a step has an unknown handler role")
                    })?),
                };
            steps.push(TemplateStep {
                status_key: step.status_key,
                handler,
                instructions: step.instructions.unwrap_or_default(),
                next_status_key: step.next_status_key,
                back_status_key: step.back_status_key,
            });
        }
        Ok(WorkflowTemplate {
            name: dto.name,
            description: dto.description,
            preamble: dto.preamble,
            steps,
        })
    }
}
