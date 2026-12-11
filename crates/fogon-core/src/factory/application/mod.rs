//! Use cases of the factory context and the ports they need.

mod adopt;
mod agent_policy;
mod apply;
mod desired;
mod doctor;
mod doctor_host;
mod harness;
mod init;
mod init_project;
mod init_projects;
mod install;
mod install_port;
mod load;
mod plan;
mod plan_text;
mod planner;
mod ports;
mod project_folders;
mod runtime_port;
mod runtime_resolution;
mod skills;
mod state_store;
mod substitution;
mod sync_port;
mod token;

#[cfg(test)]
mod apply_tests;
#[cfg(test)]
mod load_tests;
#[cfg(test)]
mod plan_tests;
#[cfg(test)]
mod project_folders_tests;
#[cfg(test)]
mod state_store_tests;
#[cfg(test)]
pub(crate) mod test_support;

pub use adopt::{AdoptTarget, ForgetTarget, adopt, forget};
pub use agent_policy::{AgentPolicy, agent_policy};
pub use apply::{ApplyReport, apply_sync};
pub use desired::{DesiredProjectAgent, desired_project_agent};
pub use doctor::{Check, CheckStatus, DoctorReport, DoctorState, OrchestratorAccess, run_doctor};
pub use doctor_host::HostTarget;
pub use harness::base_prompt;
pub use init::{
    DEFAULT_PROFILE, FactoryFileAction, InitAnswers, MachineChoice, TELEMETRY_QUESTION,
    default_draft, host_match, machine_choices, plan_factory_file, telemetry_answer, utc_stamp,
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
    station_config,
};
pub use install_port::{
    Drift, InstallOptions, InstallReport, McpSettings, PermissionsError, PermissionsInstaller,
    ProjectAgent, check_permissions, install_permissions,
};
pub use load::{ConfigIssue, LoadFactoryError, load_factory};
pub use plan::{
    AgentChange, ChangeData, FieldChange, PlanAction, PlannedChange, ProjectChange, SyncContext,
    SyncError, SyncPlan, plan_sync, sync_scope,
};
pub use ports::{Environment, FactorySource, FactorySourceError, Orchestrator, OrchestratorError};
pub use project_folders::{
    AddFolderError, AddedFolder, FolderContext, FolderProbe, FolderProject, LoadedFactory,
    OpenedProject, PROJECT_FILE, ProjectFolders, RemoveFolderError, RemovedFolder,
    add_project_folder, load_factory_with_folders, remove_project_folder,
};
pub use runtime_port::{
    AgentLogin, AuthMethod, ForeignOwner, LoginSource, LoginState, LoginStatus, ProviderState,
    ProviderStatus, RuntimeProvider,
};
pub use runtime_resolution::{Known, RuntimeResolution, resolve_runtime};
pub use skills::{
    Skill, SkillError, SkillInstallReport, SkillInstaller, SkillPack, install_skills,
};
pub use state_store::{StateError, StateStore};
pub use sync_port::{
    AgentSpec, Clock, LiveAgent, LiveProject, LiveResource, LiveRuntime, LiveWorkflow,
    LiveWorkspace, NewStatus, OrchestratorSync, ProjectSpec, RETIRED_STATUSES, RegistryEntry,
    RegistryWrite, WorkflowSpec, WorkflowStep,
};
pub use token::{
    CredentialError, CredentialKey, CredentialStore, ResolvedToken, TokenError, TokenOrigin,
    resolve_token,
};
