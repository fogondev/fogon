//! Use cases of the factory context and the ports they need.

mod agent_policy;
mod apply;
mod config_apply;
mod doctor;
mod harness;
mod init;
mod init_project;
mod init_projects;
mod install;
mod install_port;
mod load;
mod plane_target;
mod ports;
mod project_folders;
mod projects_view;
mod runtime_port;
mod skills;
mod state_store;
mod substitution;
mod token;

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod config_apply_tests;
#[cfg(test)]
mod doctor_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod project_folders_tests;
#[cfg(test)]
mod state_store_tests;
#[cfg(test)]
pub(crate) mod test_support;

pub use agent_policy::{AgentPolicy, agent_policy};
pub use apply::{
    DECLARED_SCHEMA, DeclAction, DeclChange, DeclError, DeclPlan, DeclReport, DeclarativeTarget,
    Declared, DeclaredAgent, DeclaredProject, SyncOverlay, apply_declared, execute_plan,
    export_declared, plan_declared, plan_declared_with,
};
pub use config_apply::{
    AgentChange, ApplyReport, FieldChange, PlanAction, PlannedChange, SyncContext, SyncError,
    SyncPlan, apply_sync, desired_projects, plan_sync,
};
pub use doctor::{
    Check, CheckStatus, DoctorInputs, DoctorReport, OrchestratorAccess, OrchestratorProbe,
    RuntimeFact, SandboxAccess, SandboxFact, SandboxFacts, run_doctor, uses_sandboxes,
};
pub use harness::base_prompt;
pub use init::{
    DEFAULT_PROFILE, FactoryFileAction, InitAnswers, TELEMETRY_QUESTION, default_draft,
    plan_factory_file, telemetry_answer, utc_stamp,
};
pub use init_project::{
    FileAction, Files, InitProjectError, InitProjectPlan, PlannedFile, ProjectTemplates,
    apply_init_project, plan_init_project,
};
pub use init_projects::{
    AgentCli, CliLogin, ProjectCandidate, ProjectError, ProviderProbe, default_provider,
    derive_project,
};
pub use install::{
    MEMORY_PROFILE, MachinePaths, RenderedFile, StationConfig, host_of, install_inputs,
    install_inputs_over, station_config,
};
pub use install_port::{
    Drift, InstallOptions, InstallReport, McpSettings, PermissionsError, PermissionsInstaller,
    ProjectAgent, check_permissions, install_permissions,
};
pub use load::{ConfigIssue, LoadFactoryError, load_factory};
pub use plane_target::PlaneTarget;
pub use ports::{Clock, Environment, FactorySource, FactorySourceError, OrchestratorError};
pub use project_folders::{
    AddFolderError, AddedFolder, FolderContext, FolderProbe, FolderProject, LoadedFactory,
    OpenedProject, PROJECT_FILE, ProjectFolders, RemoveFolderError, RemovedFolder,
    add_project_folder, load_factory_with_folders, remove_project_folder,
};
pub use projects_view::{ProjectsView, ViewProject};
pub use runtime_port::{
    AgentLogin, AuthMethod, ForeignOwner, LoginSource, LoginState, LoginStatus, ProviderState,
    ProviderStatus, RuntimeProvider,
};
pub use skills::{
    Skill, SkillError, SkillInstallReport, SkillInstaller, SkillPack, install_skills,
};
pub use state_store::{StateError, StateStore};
pub use token::{
    CredentialError, CredentialKey, CredentialStore, ResolvedToken, TOKEN_VARIABLE, TokenError,
    TokenOrigin, resolve_token,
};
