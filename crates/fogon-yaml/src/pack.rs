//! The brigade pack compiled into the binary (D46): the six `ROLE.md` documents and the workflow
//! template, read through the [`BrigadePack`] port.
//!
//! The files are `include_str!`ed, so the brigade a build runs is the brigade merged when it was
//! built, not whatever sits in the working tree where sync runs.

use fogon_core::factory::application::{
    BrigadePack, PackError, RoleDoc, TemplateStep, WorkflowTemplate,
};
use fogon_core::factory::domain::{
    GhCommands, GitScope, IntegrationGate, MulticaCommands, Role, RolePermissions,
};
use serde::Deserialize;

const CHIEF_OF_STAFF: &str = include_str!("../../../roles/chief-of-staff/ROLE.md");
const ARCHITECT: &str = include_str!("../../../roles/architect/ROLE.md");
const DEVELOPER: &str = include_str!("../../../roles/developer/ROLE.md");
const DEVOPS: &str = include_str!("../../../roles/devops/ROLE.md");
const CISO: &str = include_str!("../../../roles/ciso/ROLE.md");
const QA: &str = include_str!("../../../roles/qa/ROLE.md");
const CI_GATE: &str = include_str!("../../../roles/ci-gate/ROLE.md");
const WORKFLOW: &str = include_str!("../../../templates/workflow/brigade.json");

/// The pack embedded in this build.
#[derive(Debug, Clone, Copy, Default)]
pub struct EmbeddedBrigadePack;

#[derive(Deserialize)]
struct FrontMatter {
    id: String,
    description: String,
    permissions: Option<PermissionsDto>,
    #[serde(default)]
    defaults: Option<DefaultsDto>,
    #[serde(default)]
    toggles: Option<TogglesDto>,
}

/// The `toggles` header (E-002): the experiments a document carries. A key this build does not know
/// is an error, so a typo never leaves a toggle silently off.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TogglesDto {
    #[serde(default)]
    turn_meter: bool,
}

/// The `defaults` header: the provider is read by the install, the model here.
#[derive(Deserialize)]
struct DefaultsDto {
    #[serde(default)]
    model: Option<String>,
}

/// The `permissions` header; a key this build does not know is an error, not something ignored.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PermissionsDto {
    #[serde(default)]
    read: Vec<String>,
    #[serde(default)]
    write: Vec<String>,
    #[serde(default)]
    deny_write: Vec<String>,
    #[serde(default)]
    commands: Vec<String>,
    #[serde(default)]
    multica: Vec<String>,
    #[serde(default)]
    stack_commands: bool,
    #[serde(default)]
    network: bool,
    #[serde(default)]
    git_scope: Option<String>,
    #[serde(default)]
    gh: Option<Vec<String>>,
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
    status_name: Option<String>,
    handler: Option<String>,
    instructions: Option<String>,
    next_status_key: Option<String>,
    back_status_key: Option<String>,
    #[serde(default)]
    back_by_kind: std::collections::BTreeMap<String, String>,
    when: Option<WhenDto>,
}

/// The condition of a step: only `integration_gate` is known (D76).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WhenDto {
    integration_gate: String,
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
        Role::Qa => QA,
        Role::CiGate => CI_GATE,
    }
}

/// The toggles a role's document turns on, as the recipe records them (D85). A toggle is carried by
/// the pack: `handoff_tool` (E-001) is on when `permissions.commands` lists `fogon handoff`, and
/// `turn_meter` (E-002) when the front matter says `toggles: {turn_meter: true}`.
#[must_use]
pub fn role_toggles(doc: &RoleDoc) -> std::collections::BTreeMap<&'static str, bool> {
    let mut toggles = std::collections::BTreeMap::new();
    if doc
        .permissions
        .commands
        .iter()
        .any(|command| command == fogon_core::workflow::domain::ci_gate::HANDOFF_ENTRY)
    {
        toggles.insert("handoff_tool", true);
    }
    if doc.permissions.turn_meter {
        toggles.insert("turn_meter", true);
    }
    toggles
}

/// The model a role runs on (`defaults.model` of its `ROLE.md`): an alias such as `opus` or a model
/// id, never empty and without whitespace. `None` when the document sets none.
///
/// # Errors
/// [`PackError`] when the document is malformed or the model is not valid.
pub fn role_model(role: Role, text: &str) -> Result<Option<String>, PackError> {
    role_doc(role, text).map(|doc| doc.model)
}

/// The YAML between the first two `---` lines.
fn front_matter(text: &str) -> Option<&str> {
    let rest = text.strip_prefix("---\n")?;
    let end = rest.find("\n---\n")?;
    Some(&rest[..=end])
}

/// Reads and validates the document of one role from the text of its `ROLE.md`, for a role pack
/// that is a directory (an eval's baseline or candidate) and not the embedded one.
///
/// # Errors
/// [`PackError`] when the document is malformed.
pub fn role_doc(role: Role, text: &str) -> Result<RoleDoc, PackError> {
    let id = role.id();
    let yaml = front_matter(text)
        .ok_or_else(|| invalid(&format!("roles/{id}/ROLE.md has no front matter")))?;
    let front: FrontMatter = serde_saphyr::from_str_with_options(yaml, crate::options())
        .map_err(|_| invalid(&format!("roles/{id}/ROLE.md: unreadable front matter")))?;
    if front.id != id {
        return Err(invalid(&format!(
            "roles/{id}/ROLE.md: the front matter id is not {id}"
        )));
    }
    if front.description.trim().is_empty() {
        return Err(invalid(&format!(
            "roles/{id}/ROLE.md: the description is empty"
        )));
    }
    let model = front.defaults.and_then(|defaults| defaults.model);
    if let Some(model) = &model
        && (model.is_empty() || model.chars().any(char::is_whitespace))
    {
        return Err(invalid(&format!(
            "roles/{id}/ROLE.md: defaults.model must be an alias or a model id without whitespace"
        )));
    }
    let turn_meter = front.toggles.is_some_and(|toggles| toggles.turn_meter);
    let permissions = front.permissions.ok_or_else(|| {
        invalid(&format!(
            "invalid permissions in roles/{id}/ROLE.md: missing"
        ))
    })?;
    if permissions
        .commands
        .iter()
        .any(|command| command == "fogon")
    {
        return Err(invalid(&format!(
            "invalid permissions in roles/{id}/ROLE.md: fogon is not allowed as a command"
        )));
    }
    let multica = MulticaCommands::parse(&permissions.multica).map_err(|error| {
        invalid(&format!(
            "invalid permissions in roles/{id}/ROLE.md: multica: {error}"
        ))
    })?;
    let git_scope = permissions
        .git_scope
        .as_deref()
        .map(GitScope::parse)
        .transpose()
        .map_err(|value| {
            invalid(&format!(
                "invalid permissions in roles/{id}/ROLE.md: git_scope: {value} is not workdir"
            ))
        })?;
    let gh = permissions
        .gh
        .as_deref()
        .map(GhCommands::parse)
        .transpose()
        .map_err(|entry| {
            invalid(&format!(
                "invalid permissions in roles/{id}/ROLE.md: gh: {entry} is not two words"
            ))
        })?;
    Ok(RoleDoc {
        model,
        description: front.description,
        instructions: text.to_owned(),
        permissions: RolePermissions {
            read: permissions.read,
            write: permissions.write,
            deny_write: permissions.deny_write,
            commands: permissions.commands,
            multica,
            stack_commands: permissions.stack_commands,
            network: permissions.network,
            git_scope,
            gh,
            turn_meter,
        },
    })
}

impl BrigadePack for EmbeddedBrigadePack {
    fn role(&self, role: Role) -> Result<RoleDoc, PackError> {
        role_doc(role, text_of(role))
    }
    fn workflow_template(&self) -> Result<WorkflowTemplate, PackError> {
        parse_template(WORKFLOW)
    }
}

/// Reads and validates a workflow template (the embedded one, or a test's).
fn parse_template(text: &str) -> Result<WorkflowTemplate, PackError> {
    // JSON is a subset of YAML 1.2: the same parser reads it, so no JSON library is added.
    let dto: TemplateDto = serde_saphyr::from_str_with_options(text, crate::options())
        .map_err(|_| invalid("templates/workflow/brigade.json: unreadable"))?;
    let mut steps: Vec<TemplateStep> = Vec::new();
    for step in dto.steps {
        let when_gate = match &step.when {
            None => None,
            Some(when) => Some(IntegrationGate::parse(&when.integration_gate).ok_or_else(
                || invalid("brigade.json: a step has an unknown integration_gate in when"),
            )?),
        };
        // Two steps share a status key only with different `when` values (D76).
        if steps.iter().any(|seen| {
            seen.status_key == step.status_key
                && (seen.when_gate.is_none() || when_gate.is_none() || seen.when_gate == when_gate)
        }) {
            return Err(invalid("brigade.json: a status key is used twice"));
        }
        let handler = match step.handler.as_deref() {
            None => None,
            Some(id) => Some(
                Role::parse(id)
                    .ok_or_else(|| invalid("brigade.json: a step has an unknown handler role"))?,
            ),
        };
        steps.push(TemplateStep {
            status_key: step.status_key,
            status_name: step.status_name,
            handler,
            instructions: step.instructions.unwrap_or_default(),
            next_status_key: step.next_status_key,
            back_status_key: step.back_status_key,
            back_by_kind: step.back_by_kind,
            when_gate,
        });
    }
    Ok(WorkflowTemplate {
        name: dto.name,
        description: dto.description,
        preamble: dto.preamble,
        steps,
    })
}

#[cfg(test)]
#[path = "pack_tests.rs"]
mod tests;
