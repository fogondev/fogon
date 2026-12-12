//! The agents of a workspace for the desktop (S1, S12, D138, D140): list, create from a template,
//! edit, delete, and assign them to projects. Every route is scoped to a workspace the way
//! `GET /v1/projects` is (`?workspace=`, `default` when it is left out); the routes of a project
//! use the workspace the orchestrator holds the project in.
//!
//! Nothing here knows where the orchestrator lives: the local control plane and the remote
//! `UserClient` sit behind [`AgentDesk`], the same port the sync and `fogon apply` write through
//! (`DeclarativeTarget`) plus what they never need (the templates and the delete).

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use fogon_brasa::MemoryReview;
use fogon_core::factory::application::{DeclarativeTarget, PlaneTarget};
use fogon_core::work::application::wire::{
    AgentDto, AgentTemplateDto, McpServerDto, ProfileDto, mcp_servers_from,
};
use fogon_core::work::application::{AgentOverrides, ControlPlane, WorkError};
use fogon_core::work::domain::{
    Agent, AgentName, CanCreate, DomainError, HostPattern, McpServer, TalkConfig, TalkSettings,
    WorkspaceName, validate_harness, validate_sandbox_image,
};
use fogon_orchestrator_client::UserClient;
use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::app::{App, Params, failure, setup_required};
use crate::engine::Engine;
use crate::query;

/// Where the agents of one workspace live: the control plane in this process, or the remote
/// orchestrator.
#[async_trait::async_trait]
pub(crate) trait AgentDesk: Send + Sync {
    /// Agents, projects and assignments, through the port the sync uses.
    fn target(&self) -> &dyn DeclarativeTarget;

    /// The templates an agent can be created from.
    async fn templates(&self) -> Result<Vec<AgentTemplateDto>, WorkError>;

    /// Deletes an agent: its assignments and the tickets that named it go with it.
    async fn delete_agent(&self, name: &AgentName) -> Result<(), WorkError>;

    /// Whether the orchestrator is another machine: its failures are `502`, not `500`.
    fn remote(&self) -> bool;

    /// The proposals for the memory of the agents, when this machine holds that memory (D146).
    /// A remote orchestrator keeps it on its own machine.
    fn memory(&self) -> Option<Arc<dyn MemoryReview>> {
        None
    }
}

/// A workspace of the control plane inside this process.
pub(crate) struct LocalDesk {
    plane: ControlPlane,
    workspace: WorkspaceName,
    target: PlaneTarget,
    memory: Option<Arc<dyn MemoryReview>>,
}

impl LocalDesk {
    pub(crate) fn new(
        plane: ControlPlane,
        workspace: WorkspaceName,
        memory: Option<Arc<dyn MemoryReview>>,
    ) -> Self {
        let target = PlaneTarget::new(plane.clone(), workspace.clone());
        Self {
            plane,
            workspace,
            target,
            memory,
        }
    }
}

#[async_trait::async_trait]
impl AgentDesk for LocalDesk {
    fn target(&self) -> &dyn DeclarativeTarget {
        &self.target
    }

    async fn templates(&self) -> Result<Vec<AgentTemplateDto>, WorkError> {
        Ok(self
            .plane
            .agent_templates()
            .iter()
            .map(AgentTemplateDto::from)
            .collect())
    }

    async fn delete_agent(&self, name: &AgentName) -> Result<(), WorkError> {
        self.plane.delete_agent(&self.workspace, name).await
    }

    fn remote(&self) -> bool {
        false
    }

    fn memory(&self) -> Option<Arc<dyn MemoryReview>> {
        self.memory.clone()
    }
}

/// A workspace of a remote orchestrator, through the user's token.
pub(crate) struct RemoteDesk(pub(crate) UserClient);

#[async_trait::async_trait]
impl AgentDesk for RemoteDesk {
    fn target(&self) -> &dyn DeclarativeTarget {
        &self.0
    }

    async fn templates(&self) -> Result<Vec<AgentTemplateDto>, WorkError> {
        self.0.agent_templates().await
    }

    async fn delete_agent(&self, name: &AgentName) -> Result<(), WorkError> {
        self.0.delete_agent(name).await
    }

    fn remote(&self) -> bool {
        true
    }
}

/// An agent with the projects it is assigned to and the ones that have it as their default.
struct Entry {
    agent: Agent,
    projects: Vec<String>,
    default_for: Vec<String>,
}

impl Entry {
    /// The contract's `Agent`: the profile is the three fields the desktop edits.
    fn json(&self) -> Value {
        let agent = &self.agent;
        let profile = ProfileDto::from(&agent.profile);
        let dto = AgentDto::from(agent);
        json!({
            "workspace": dto.workspace,
            "name": dto.name,
            "template": dto.template,
            "instructions": dto.instructions,
            "skills": dto.skills,
            "profile": {
                "provider": profile.provider,
                "model": profile.model,
                "effort": profile.effort,
            },
            "max_parallel_runs": dto.max_parallel_runs,
            "talk": {
                "enabled": dto.talk.enabled,
                "model": dto.talk.model,
                "effort": dto.talk.effort,
                "budget_tokens": dto.talk.budget_tokens,
            },
            "sandbox": {"image": dto.sandbox.image},
            "mcp_servers": dto.mcp_servers,
            "egress": {"allow": egress_allow(agent)},
            "harness": dto.harness,
            "can_create": dto.can_create,
            "projects": self.projects,
            "default_for": self.default_for,
            "created_at": rfc3339(dto.created_at),
            "updated_at": rfc3339(dto.updated_at),
        })
    }
}

/// The hosts added to the agent (`guardrails.network.allow`), sorted: the contract's `egress.allow`.
fn egress_allow(agent: &Agent) -> Vec<String> {
    let mut hosts: Vec<String> = agent
        .guardrails
        .network
        .allow
        .iter()
        .map(|host| host.as_str().to_owned())
        .collect();
    hosts.sort();
    hosts
}

pub(crate) fn rfc3339(millis: i64) -> Option<String> {
    fogon_core::shared::domain::format_rfc3339(millis)
}

/// Every agent of the workspace with its assignments, by name.
async fn entries(desk: &dyn AgentDesk) -> Result<Vec<Entry>, WorkError> {
    let target = desk.target();
    let agents = target.agents().await?;
    let mut assigned: BTreeMap<AgentName, Vec<String>> = BTreeMap::new();
    let mut defaults: BTreeMap<AgentName, Vec<String>> = BTreeMap::new();
    for project in target.projects().await? {
        if let Some(default) = &project.default_agent {
            defaults
                .entry(default.clone())
                .or_default()
                .push(project.name.clone());
        }
        for agent in target.assigned(&project.name).await? {
            assigned
                .entry(agent)
                .or_default()
                .push(project.name.clone());
        }
    }
    let mut found: Vec<Entry> = agents
        .into_iter()
        .map(|agent| Entry {
            projects: assigned.remove(&agent.name).unwrap_or_default(),
            default_for: defaults.remove(&agent.name).unwrap_or_default(),
            agent,
        })
        .collect();
    found.sort_by(|a, b| a.agent.name.cmp(&b.agent.name));
    for entry in &mut found {
        entry.projects.sort();
        entry.default_for.sort();
    }
    Ok(found)
}

/// One agent of the workspace.
async fn entry(desk: &dyn AgentDesk, name: &AgentName) -> Result<Entry, WorkError> {
    entries(desk)
        .await?
        .into_iter()
        .find(|entry| &entry.agent.name == name)
        .ok_or_else(|| WorkError::NotFound {
            kind: "agent",
            id: fogon_core::shared::domain::quote(name.as_str()),
        })
}

/// The answer to an orchestrator failure, in the contract's codes.
pub(crate) fn refusal(error: &WorkError, remote: bool) -> Response {
    match error {
        WorkError::NotFound { kind, .. } => failure(
            StatusCode::NOT_FOUND,
            "not_found",
            &format!("no such {kind}"),
        ),
        WorkError::Domain(why @ DomainError::BudgetExhausted { .. }) => {
            failure(StatusCode::CONFLICT, "budget_exhausted", &why.to_string())
        }
        WorkError::Domain(why @ DomainError::AgentDeleted) => {
            failure(StatusCode::CONFLICT, "agent_deleted", &why.to_string())
        }
        WorkError::Domain(why) => {
            failure(StatusCode::BAD_REQUEST, "invalid_body", &why.to_string())
        }
        WorkError::Conflict(why) => {
            let message: String = why.chars().take(300).collect();
            failure(StatusCode::CONFLICT, "conflict", &message)
        }
        WorkError::Forbidden(_) => failure(
            StatusCode::FORBIDDEN,
            "forbidden",
            "the orchestrator does not allow this token to do that",
        ),
        WorkError::LeaseLost { .. } | WorkError::Unavailable(_) | WorkError::Corrupt(_) => {
            if remote {
                failure(
                    StatusCode::BAD_GATEWAY,
                    "orchestrator_unavailable",
                    "the orchestrator could not be reached or refused the change",
                )
            } else {
                failure(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal",
                    "the state could not be read",
                )
            }
        }
    }
}

/// The workspace of the query: `default` when none is named.
pub(crate) fn workspace_of(params: Params) -> Result<WorkspaceName, Response> {
    let named = match params {
        Ok(Query(pairs)) => query::workspace(&pairs),
        Err(_) => Err("the query is not valid"),
    }
    .map_err(|message| failure(StatusCode::BAD_REQUEST, "invalid_query", message))?;
    WorkspaceName::new(
        named
            .as_deref()
            .unwrap_or(fogon_core::work::domain::DEFAULT_WORKSPACE),
    )
    .map_err(|_| {
        failure(
            StatusCode::BAD_REQUEST,
            "invalid_query",
            "the workspace filter is not valid",
        )
    })
}

fn agent_name(text: &str) -> Result<AgentName, Response> {
    AgentName::new(text)
        .map_err(|why| failure(StatusCode::BAD_REQUEST, "invalid_name", &why.to_string()))
}

fn invalid_body(why: &str) -> Response {
    failure(StatusCode::BAD_REQUEST, "invalid_body", why)
}

/// `null` is a value (`Some(None)`), a missing member is not (`None`).
#[allow(clippy::option_option)] // three states: absent, null (clear) and a value
fn nullable<'de, D, T>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::<T>::deserialize(deserializer).map(Some)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(clippy::option_option)] // absent keeps the value, null clears it
struct Talk {
    enabled: Option<bool>,
    #[serde(default, deserialize_with = "nullable")]
    model: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    effort: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    budget_tokens: Option<Option<u64>>,
}

impl Talk {
    /// The settings a new agent starts with: what the body names, the rest unset.
    fn settings(&self) -> TalkSettings {
        TalkSettings {
            model: self.model.clone().flatten(),
            effort: self.effort.clone().flatten(),
            budget_tokens: self.budget_tokens.flatten(),
        }
    }
}

/// The sandbox of an agent (T3.7): absent keeps the image, null clears it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(clippy::option_option)] // absent keeps the value, null clears it
struct Sandbox {
    #[serde(default, deserialize_with = "nullable")]
    image: Option<Option<String>>,
}

/// The egress of an agent: the hosts added to the ones Fogón computes.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Egress {
    allow: Vec<String>,
}

/// The body of `POST /v1/agents`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CreateBody {
    name: String,
    template: Option<String>,
    instructions: Option<String>,
    skills: Option<Vec<String>>,
    provider: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    max_parallel_runs: Option<u32>,
    talk: Option<Talk>,
    sandbox: Option<Sandbox>,
    mcp_servers: Option<Vec<McpServerDto>>,
    harness: Option<String>,
    can_create: Option<String>,
}

/// The body of `POST /v1/agents/{agent}`: what it names changes, the rest stays.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(clippy::option_option)] // absent keeps the value, null clears it
struct UpdateBody {
    instructions: Option<String>,
    skills: Option<Vec<String>>,
    provider: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    model: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    effort: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    max_parallel_runs: Option<Option<u32>>,
    talk: Option<Talk>,
    sandbox: Option<Sandbox>,
    /// The whole list: it replaces the agent's servers (an empty one clears them).
    mcp_servers: Option<Vec<McpServerDto>>,
    /// The whole list of added hosts: it replaces the agent's (an empty one clears them).
    egress: Option<Egress>,
    /// Absent keeps the harness, null clears it.
    #[serde(default, deserialize_with = "nullable")]
    harness: Option<Option<String>>,
    /// Absent keeps it, null goes back to the default of the agent's level.
    #[serde(default, deserialize_with = "nullable")]
    can_create: Option<Option<String>>,
}

/// The body that names an agent.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AgentRef {
    agent: String,
}

pub(crate) fn parse<T: serde::de::DeserializeOwned>(body: &Bytes) -> Result<T, Response> {
    serde_json::from_slice(body)
        .map_err(|_| invalid_body("the body is not the JSON object this route takes"))
}

fn checked_cap(cap: Option<u32>) -> Result<(), Response> {
    if cap == Some(0) {
        Err(invalid_body(
            "max_parallel_runs must be at least 1 (leave it out for no cap)",
        ))
    } else {
        Ok(())
    }
}

fn checked_provider(provider: Option<&String>) -> Result<(), Response> {
    if provider.is_some_and(|text| text.trim().is_empty()) {
        Err(invalid_body("the provider cannot be empty"))
    } else {
        Ok(())
    }
}

fn checked_image(sandbox: Option<&Sandbox>) -> Result<(), Response> {
    match sandbox.and_then(|sandbox| sandbox.image.as_ref()?.as_deref()) {
        Some(image) => validate_sandbox_image(image).map_err(|e| invalid_body(&e.to_string())),
        None => Ok(()),
    }
}

fn checked_can_create(can_create: Option<&str>) -> Result<(), Response> {
    can_create.map_or(Ok(()), |name| {
        CanCreate::parse(name)
            .map(|_| ())
            .map_err(|e| invalid_body(&e.to_string()))
    })
}

fn checked_harness(harness: Option<&str>) -> Result<(), Response> {
    harness.map_or(Ok(()), |harness| {
        validate_harness(harness).map_err(|e| invalid_body(&e.to_string()))
    })
}

/// The servers of a body as the domain takes them, or the answer that names the bad one.
fn checked_servers(servers: Option<Vec<McpServerDto>>) -> Result<Option<Vec<McpServer>>, Response> {
    servers
        .map(|servers| mcp_servers_from(servers).map_err(|e| invalid_body(&e.to_string())))
        .transpose()
}

/// The hosts of a body as the domain takes them (names or `*.` wildcards), or the answer that
/// names the bad one.
fn checked_egress(egress: Option<&Egress>) -> Result<Option<Vec<HostPattern>>, Response> {
    egress
        .map(|egress| {
            egress
                .allow
                .iter()
                .map(|host| HostPattern::new(host).map_err(|e| invalid_body(&e.to_string())))
                .collect()
        })
        .transpose()
}

/// The engine, or the answer when there is none (setup mode).
pub(crate) fn engine_of(app: &App) -> Result<&Arc<Engine>, Response> {
    app.engine.as_ref().ok_or_else(setup_required)
}

/// `GET /v1/agent-templates`.
pub(crate) async fn templates(State(app): State<Arc<App>>, params: Params) -> Response {
    let (engine, workspace) = match (engine_of(&app), workspace_of(params)) {
        (Ok(engine), Ok(workspace)) => (engine, workspace),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    let desk = engine.agent_desk(&workspace);
    match desk.templates().await {
        Ok(found) => Json(json!({"templates": found})).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `GET /v1/agents`.
pub(crate) async fn list(State(app): State<Arc<App>>, params: Params) -> Response {
    let (engine, workspace) = match (engine_of(&app), workspace_of(params)) {
        (Ok(engine), Ok(workspace)) => (engine, workspace),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    let desk = engine.agent_desk(&workspace);
    match entries(&*desk).await {
        Ok(found) => {
            let agents: Vec<Value> = found.iter().map(Entry::json).collect();
            Json(json!({"agents": agents})).into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `GET /v1/agents/{agent}`.
pub(crate) async fn get_one(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    params: Params,
) -> Response {
    let (engine, workspace) = match (engine_of(&app), workspace_of(params)) {
        (Ok(engine), Ok(workspace)) => (engine, workspace),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    let Ok(name) = AgentName::new(&name) else {
        return failure(StatusCode::NOT_FOUND, "not_found", "no such agent");
    };
    let desk = engine.agent_desk(&workspace);
    match entry(&*desk, &name).await {
        Ok(found) => Json(found.json()).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `POST /v1/agents`: an agent from a template (the generic one when none is named).
pub(crate) async fn create(State(app): State<Arc<App>>, params: Params, body: Bytes) -> Response {
    let (engine, workspace) = match (engine_of(&app), workspace_of(params)) {
        (Ok(engine), Ok(workspace)) => (engine, workspace),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    let request: CreateBody = match parse(&body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let name = match agent_name(&request.name) {
        Ok(name) => name,
        Err(response) => return response,
    };
    if let Err(response) = checked_cap(request.max_parallel_runs)
        .and_then(|()| checked_provider(request.provider.as_ref()))
        .and_then(|()| checked_image(request.sandbox.as_ref()))
        .and_then(|()| checked_harness(request.harness.as_deref()))
        .and_then(|()| checked_can_create(request.can_create.as_deref()))
    {
        return response;
    }
    let mcp_servers = match checked_servers(request.mcp_servers.clone()) {
        Ok(servers) => servers,
        Err(response) => return response,
    };
    let desk = engine.agent_desk(&workspace);
    let overrides = AgentOverrides {
        instructions: request.instructions.clone(),
        skills: request.skills.clone(),
        profile: None,
        provider: request.provider.clone(),
        model: request.model.clone(),
        effort: request.effort.clone(),
        max_parallel_runs: request.max_parallel_runs,
        talk: request
            .talk
            .as_ref()
            .and_then(|talk| talk.enabled)
            .map(|enabled| TalkConfig { enabled }),
        talk_settings: request.talk.as_ref().map(Talk::settings),
        guardrails: None,
        sandbox_image: request
            .sandbox
            .as_ref()
            .and_then(|sandbox| sandbox.image.clone().flatten()),
        mcp_servers,
        harness: request.harness.clone(),
        // Checked above: an unknown name never gets here.
        can_create: request
            .can_create
            .as_deref()
            .and_then(|name| CanCreate::parse(name).ok()),
    };
    let result = async {
        desk.target()
            .create_agent(&name, request.template.as_deref(), overrides)
            .await?;
        entry(&*desk, &name).await
    }
    .await;
    match result {
        Ok(found) => (StatusCode::CREATED, Json(found.json())).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// The talk fields a body names change; the others stay.
fn apply_talk(agent: &mut Agent, talk: Talk) {
    if let Some(enabled) = talk.enabled {
        agent.talk = TalkConfig { enabled };
    }
    if let Some(model) = talk.model {
        agent.talk_settings.model = model;
    }
    if let Some(effort) = talk.effort {
        agent.talk_settings.effort = effort;
    }
    if let Some(budget) = talk.budget_tokens {
        agent.talk_settings.budget_tokens = budget;
    }
}

/// `POST /v1/agents/{agent}`: what the body names changes; the template never does.
pub(crate) async fn update(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    params: Params,
    body: Bytes,
) -> Response {
    let (engine, workspace) = match (engine_of(&app), workspace_of(params)) {
        (Ok(engine), Ok(workspace)) => (engine, workspace),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    let Ok(name) = AgentName::new(&name) else {
        return failure(StatusCode::NOT_FOUND, "not_found", "no such agent");
    };
    let request: UpdateBody = match parse(&body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    if let Err(response) = checked_cap(request.max_parallel_runs.flatten())
        .and_then(|()| checked_provider(request.provider.as_ref()))
        .and_then(|()| checked_image(request.sandbox.as_ref()))
        .and_then(|()| checked_harness(request.harness.as_ref().and_then(|h| h.as_deref())))
        .and_then(|()| checked_can_create(request.can_create.as_ref().and_then(|c| c.as_deref())))
    {
        return response;
    }
    let mcp_servers = match checked_servers(request.mcp_servers.clone()) {
        Ok(servers) => servers,
        Err(response) => return response,
    };
    let egress = match checked_egress(request.egress.as_ref()) {
        Ok(egress) => egress,
        Err(response) => return response,
    };
    let desk = engine.agent_desk(&workspace);
    let result = async {
        let mut agent = entry(&*desk, &name).await?.agent;
        if let Some(instructions) = request.instructions {
            agent.instructions = instructions;
        }
        if let Some(skills) = request.skills {
            agent.skills = skills;
        }
        if let Some(provider) = request.provider {
            agent.profile.provider = provider;
        }
        if let Some(model) = request.model {
            agent.profile.model = model;
        }
        if let Some(effort) = request.effort {
            agent.profile.effort = effort;
        }
        if let Some(cap) = request.max_parallel_runs {
            agent.max_parallel_runs = cap;
        }
        if let Some(talk) = request.talk {
            apply_talk(&mut agent, talk);
        }
        if let Some(image) = request.sandbox.and_then(|sandbox| sandbox.image) {
            agent.sandbox_image = image;
        }
        if let Some(harness) = request.harness {
            agent.harness = harness;
        }
        if let Some(can_create) = request.can_create {
            agent.can_create = can_create.as_deref().map(CanCreate::parse).transpose()?;
        }
        if let Some(servers) = mcp_servers {
            agent.mcp_servers = servers;
        }
        if let Some(hosts) = egress {
            agent.guardrails.network.allow = hosts;
        }
        desk.target().edit_agent(&agent).await?;
        entry(&*desk, &name).await
    }
    .await;
    match result {
        Ok(found) => Json(found.json()).into_response(),
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// `DELETE /v1/agents/{agent}`.
pub(crate) async fn delete(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    params: Params,
) -> Response {
    let (engine, workspace) = match (engine_of(&app), workspace_of(params)) {
        (Ok(engine), Ok(workspace)) => (engine, workspace),
        (Err(response), _) | (_, Err(response)) => return response,
    };
    let Ok(name) = AgentName::new(&name) else {
        return failure(StatusCode::NOT_FOUND, "not_found", "no such agent");
    };
    let desk = engine.agent_desk(&workspace);
    match desk.delete_agent(&name).await {
        Ok(()) => {
            engine.refresh_projects().await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

/// The desk of the workspace a project is in, or the `404`.
async fn desk_of_project(engine: &Engine, project: &str) -> Result<Box<dyn AgentDesk>, Response> {
    let synced = engine.synced().await.map_err(|_| {
        failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            "the state could not be read",
        )
    })?;
    let workspace = synced
        .get(project)
        .and_then(|name| WorkspaceName::new(name).ok())
        .ok_or_else(|| failure(StatusCode::NOT_FOUND, "not_found", "no such project"))?;
    Ok(engine.agent_desk(&workspace))
}

/// `POST /v1/projects/{project}/agents`: assigns an agent; twice changes nothing.
pub(crate) async fn assign(
    State(app): State<Arc<App>>,
    Path(project): Path<String>,
    body: Bytes,
) -> Response {
    let named = project.clone();
    project_write(&app, &project, &body, |desk, name| async move {
        desk.target().assign_agent(&named, &name).await?;
        entry(&*desk, &name).await
    })
    .await
}

/// `POST /v1/projects/{project}/default-agent`: the project's tickets go to this agent; it is
/// assigned when it was not.
pub(crate) async fn set_default(
    State(app): State<Arc<App>>,
    Path(project): Path<String>,
    body: Bytes,
) -> Response {
    let named = project.clone();
    project_write(&app, &project, &body, |desk, name| async move {
        desk.target().set_default_agent(&named, &name).await?;
        entry(&*desk, &name).await
    })
    .await
}

/// A write of the project's agents that names one in its body and answers with it.
async fn project_write<F, Fut>(app: &App, project: &str, body: &Bytes, write: F) -> Response
where
    F: FnOnce(Arc<dyn AgentDesk>, AgentName) -> Fut,
    Fut: std::future::Future<Output = Result<Entry, WorkError>>,
{
    let engine = match engine_of(app) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    let request: AgentRef = match parse(body) {
        Ok(request) => request,
        Err(response) => return response,
    };
    let name = match agent_name(&request.agent) {
        Ok(name) => name,
        Err(response) => return response,
    };
    let desk: Arc<dyn AgentDesk> = match desk_of_project(engine, project).await {
        Ok(desk) => Arc::from(desk),
        Err(response) => return response,
    };
    let remote = desk.remote();
    match write(desk, name).await {
        Ok(found) => {
            // The chat's agent and the stations follow the project's agents.
            engine.refresh_projects().await;
            Json(found.json()).into_response()
        }
        Err(error) => refusal(&error, remote),
    }
}

/// `DELETE /v1/projects/{project}/agents/{agent}`: takes an agent off a project; the project's
/// default agent cannot be taken off.
pub(crate) async fn unassign(
    State(app): State<Arc<App>>,
    Path((project, agent)): Path<(String, String)>,
) -> Response {
    let engine = match engine_of(&app) {
        Ok(engine) => engine,
        Err(response) => return response,
    };
    let Ok(name) = AgentName::new(&agent) else {
        return failure(StatusCode::NOT_FOUND, "not_found", "no such agent");
    };
    let desk = match desk_of_project(engine, &project).await {
        Ok(desk) => desk,
        Err(response) => return response,
    };
    match desk.target().unassign_agent(&project, &name).await {
        Ok(()) => {
            engine.refresh_projects().await;
            StatusCode::NO_CONTENT.into_response()
        }
        Err(error) => refusal(&error, desk.remote()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_spent_budget_is_a_409_with_its_own_code() {
        let error = WorkError::Domain(DomainError::BudgetExhausted {
            spent: 10,
            budget: 10,
        });
        let response = refusal(&error, false);
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("body");
        let json: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json["error"]["code"], "budget_exhausted");
    }

    #[tokio::test]
    async fn a_deleted_agents_conversation_is_a_409_with_its_own_code() {
        let response = refusal(&WorkError::Domain(DomainError::AgentDeleted), false);
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), 4096)
            .await
            .expect("body");
        let json: Value = serde_json::from_slice(&body).expect("json");
        assert_eq!(json["error"]["code"], "agent_deleted");
        assert_eq!(
            json["error"]["message"],
            "this conversation's agent was deleted"
        );
    }
}
