use crate::factory::domain::{IntegrationGate, Role, RolePermissions};

/// The document of one role of the brigade pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleDoc {
    /// One line about the role (`description` of the front matter).
    pub description: String,
    /// The whole `ROLE.md`, verbatim: what the agent gets as instructions.
    pub instructions: String,
    /// What the role may do (the permissions of the front matter).
    pub permissions: RolePermissions,
    /// The model the role runs on (`defaults.model`), when its document sets one.
    pub model: Option<String>,
}

/// One step of the workflow template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateStep {
    /// Status the step belongs to.
    pub status_key: String,
    /// Name sync gives the status when it has to create it; without one, it derives it from the key.
    pub status_name: Option<String>,
    /// Role that handles the step, when an agent does.
    pub handler: Option<Role>,
    /// Instructions of the step (without the preamble).
    pub instructions: String,
    /// Status the handler moves the issue to when done.
    pub next_status_key: Option<String>,
    /// Status the issue goes back to when the work needs changes.
    pub back_status_key: Option<String>,
    /// The send-back by the issue's `fogon_kind`, when it is not `back_status_key`.
    pub back_by_kind: std::collections::BTreeMap<String, String>,
    /// When set, the step belongs only to the projects with this integration gate (D76): two
    /// steps may share a status key when they have different gates.
    pub when_gate: Option<IntegrationGate>,
}

/// The workflow template of the brigade (D31).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowTemplate {
    /// Name; a project's workflow is `<name> (<project>)`.
    pub name: String,
    /// Description of the template.
    pub description: String,
    /// Text put before the instructions of every handled step. It may use the placeholders
    /// `{project}`, `{project_repo}`, `{memory_repo}` and `{human_language}`.
    pub preamble: String,
    /// Steps, in order.
    pub steps: Vec<TemplateStep>,
}

/// Why the brigade pack cannot be read.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PackError {
    /// A document of the pack is missing or malformed.
    #[error("brigade pack: {0}")]
    Invalid(String),
}

/// Port to the brigade pack: the role documents and the workflow template (D46). The pack is
/// compiled into the Fogón build; it is read-only.
pub trait BrigadePack: Send + Sync {
    /// The document of a role.
    ///
    /// # Errors
    /// [`PackError`] when the document is missing or malformed.
    fn role(&self, role: Role) -> Result<RoleDoc, PackError>;

    /// The workflow template.
    ///
    /// # Errors
    /// [`PackError`] when the template is missing or malformed.
    fn workflow_template(&self) -> Result<WorkflowTemplate, PackError>;
}
