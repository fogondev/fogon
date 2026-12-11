//! [`OrchestratorSync`] over the Multica REST API, coded against contract 1.1.0.
//!
//! Every request carries the sensitive `Authorization` header and `X-Workspace-Slug`. Only the
//! fields the contract lists are sent. Remote IDs that go in a path or a body must be canonical
//! UUIDs and are checked before any request. Response bodies are capped (8 MiB for lists, 1 MiB
//! otherwise) and never copied into errors.

use std::collections::HashMap;
use std::sync::PoisonError;

use async_trait::async_trait;
use fogon_core::factory::application::{
    AgentSpec, LiveAgent, LiveProject, LiveResource, LiveRuntime, LiveWorkflow, LiveWorkspace,
    NewStatus, OrchestratorError, OrchestratorSync, ProjectSpec, RegistryEntry, RegistryWrite,
    WorkflowSpec, WorkflowStep,
};
use fogon_core::factory::domain::RemoteId;
use reqwest::Method;
use reqwest::header::{AUTHORIZATION, CONTENT_TYPE};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{Map, Value, json};

use crate::{Failure, MAX_BODY_BYTES, MAX_LIST_BYTES, MulticaOrchestrator};

type Result<T> = std::result::Result<T, OrchestratorError>;

/// A request that was answered with a 2xx, whose body is still unread.
pub(crate) struct Sent {
    response: reqwest::Response,
    operation: String,
}

impl Sent {
    /// A response header as text; `None` when it is absent or not text.
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.response.headers().get(name)?.to_str().ok()
    }
}

const WORKSPACES: &str = "/api/workspaces";
const WORKSPACE: &str = "/api/workspaces/{id}";
const STATUSES: &str = "/api/issue-statuses";
const RUNTIMES: &str = "/api/runtimes";
const AGENTS: &str = "/api/agents";
const AGENT: &str = "/api/agents/{id}";
const AGENT_ARCHIVE: &str = "/api/agents/{id}/archive";
const WORKFLOWS: &str = "/api/issue-workflows";
const WORKFLOW: &str = "/api/issue-workflows/{id}";
const PROJECTS: &str = "/api/projects";
const PROJECT: &str = "/api/projects/{id}";
const PROJECT_ARCHIVE: &str = "/api/projects/{id}/archive";
const PROJECT_WORKFLOW: &str = "/api/projects/{id}/workflow";
const RESOURCES: &str = "/api/projects/{id}/resources";
const RESOURCE: &str = "/api/projects/{id}/resources/{resourceId}";

// ---- response shapes: only the fields the contract lists ----

#[derive(Deserialize)]
pub(crate) struct WorkspaceRow {
    pub(crate) id: Option<String>,
    slug: String,
    repos: Option<Vec<Box<RawValue>>>,
}

#[derive(Deserialize)]
struct RepoUrl {
    url: String,
}

#[derive(Deserialize)]
struct StatusRows {
    statuses: Vec<StatusRow>,
}

#[derive(Deserialize)]
struct StatusRow {
    key: String,
}

#[derive(Deserialize)]
struct RuntimeRow {
    id: String,
    daemon_id: Option<String>,
    name: String,
    custom_name: Option<String>,
    provider: String,
    runtime_mode: String,
    status: String,
}

#[derive(Deserialize)]
struct AgentRow {
    id: String,
    name: String,
    description: Option<String>,
    instructions: Option<String>,
    runtime_id: String,
    #[serde(default)]
    model: Option<String>,
    archived_at: Option<String>,
}

#[derive(Deserialize)]
struct WorkflowRows {
    workflows: Vec<WorkflowRow>,
}

#[derive(Deserialize)]
struct WorkflowRow {
    id: String,
    name: String,
    description: Option<String>,
    is_default: bool,
    project_ids: Option<Vec<String>>,
    steps: Vec<StepRow>,
}

#[derive(Deserialize)]
struct StepRow {
    status_key: String,
    handler: HandlerRow,
    instructions: Option<String>,
    next_status_key: Option<String>,
    back_status_key: Option<String>,
}

#[derive(Deserialize)]
struct HandlerRow {
    #[serde(rename = "type")]
    kind: String,
    id: Option<String>,
}

#[derive(Deserialize)]
struct ProjectRows {
    projects: Vec<ProjectRow>,
}

#[derive(Deserialize)]
struct ProjectRow {
    id: String,
    title: String,
    workflow_id: Option<String>,
    archived_at: Option<String>,
}

#[derive(Deserialize)]
struct ResourceRows {
    resources: Vec<ResourceRow>,
}

#[derive(Deserialize)]
struct ResourceRow {
    id: String,
    resource_type: String,
    resource_ref: Option<ResourceRef>,
}

#[derive(Deserialize)]
struct ResourceRef {
    url: Option<String>,
}

#[derive(Deserialize)]
struct Created {
    id: String,
}

// ---- helpers ----

pub(crate) fn unexpected(reason: impl Into<String>) -> OrchestratorError {
    OrchestratorError::UnexpectedResponse(reason.into())
}

fn flatten(failure: Failure) -> OrchestratorError {
    failure.into_error()
}

fn decode<T: for<'de> Deserialize<'de>>(body: &[u8], operation: &str) -> Result<T> {
    serde_json::from_slice(body).map_err(|_| {
        unexpected(format!(
            "{operation} returned a body that is not the expected JSON"
        ))
    })
}

fn remote(value: &str) -> Result<RemoteId> {
    RemoteId::new(value).map_err(|_| unexpected("the orchestrator sent an unusable ID"))
}

/// A canonical UUID (36 characters, hex digits and four dashes), or an error that does not echo it.
fn uuid(id: &RemoteId) -> Result<&str> {
    uuid_text(id.as_str())
}

pub(crate) fn uuid_text(text: &str) -> Result<&str> {
    let canonical = text.len() == 36
        && text.bytes().enumerate().all(|(at, byte)| {
            if matches!(at, 8 | 13 | 18 | 23) {
                byte == b'-'
            } else {
                byte.is_ascii_hexdigit()
            }
        });
    if canonical {
        Ok(text)
    } else {
        Err(unexpected("a remote ID is not a UUID; nothing was sent"))
    }
}

/// Fills `{id}` and `{resourceId}` of a path template; every ID must be a UUID.
fn fill(template: &str, ids: &[&RemoteId]) -> Result<String> {
    let mut path = template.to_owned();
    for (placeholder, id) in ["{id}", "{resourceId}"].into_iter().zip(ids) {
        path = path.replace(placeholder, uuid(id)?);
    }
    Ok(path)
}

pub(crate) fn encode(value: &Value) -> Result<Vec<u8>> {
    serde_json::to_vec(value).map_err(|_| unexpected("a request body could not be written"))
}

fn handler_json(handler: Option<&RemoteId>) -> Result<Value> {
    Ok(match handler {
        Some(id) => json!({"type": "agent", "id": uuid(id)?}),
        None => json!({"type": "none"}),
    })
}

fn workflow_body(workflow: &WorkflowSpec) -> Result<Vec<u8>> {
    let mut steps = Vec::with_capacity(workflow.steps.len());
    for step in &workflow.steps {
        let mut object = Map::new();
        object.insert("status_key".into(), json!(step.status_key));
        object.insert("handler".into(), handler_json(step.handler.as_ref())?);
        if !step.instructions.is_empty() {
            object.insert("instructions".into(), json!(step.instructions));
        }
        if let Some(next) = &step.next_status_key {
            object.insert("next_status_key".into(), json!(next));
        }
        if let Some(back) = &step.back_status_key {
            object.insert("back_status_key".into(), json!(back));
        }
        steps.push(Value::Object(object));
    }
    encode(&json!({
        "name": workflow.name,
        "description": workflow.description,
        "steps": steps,
    }))
}

fn repo_resource(url: &str) -> Value {
    json!({"resource_type": "github_repo", "resource_ref": {"url": url}})
}

fn step_from(row: StepRow) -> Result<WorkflowStep> {
    let handler = match (row.handler.kind.as_str(), row.handler.id) {
        ("none", _) => None,
        ("agent", Some(id)) => Some(remote(&id)?),
        // A handler this version does not know: a marker no rendered step can equal, so the step
        // differs and is rewritten with a handler sync understands.
        _ => Some(remote("unknown-handler")?),
    };
    let present = |value: Option<String>| value.filter(|text| !text.is_empty());
    Ok(WorkflowStep {
        status_key: row.status_key,
        handler,
        instructions: row.instructions.unwrap_or_default(),
        next_status_key: present(row.next_status_key),
        back_status_key: present(row.back_status_key),
    })
}

impl MulticaOrchestrator {
    /// One authenticated request; non-2xx answers are mapped to errors here. The answer body is
    /// left unread (writes whose body the contract does not read just drop the [`Sent`]).
    pub(crate) async fn call(
        &self,
        method: Method,
        template: &str,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> Result<Sent> {
        let operation = format!("{method} {template}");
        let write = method != Method::GET;
        let mut request = self
            .client
            .request(method, format!("{}{path}", self.base_url))
            .header(AUTHORIZATION, self.authorization.clone())
            .header(
                self.workspace_header_name.clone(),
                self.workspace_header.clone(),
            );
        if let Some(body) = body {
            request = request.header(CONTENT_TYPE, "application/json").body(body);
        }
        let response = request
            .send()
            .await
            .map_err(|error| flatten(self.unreachable(&error)))?;
        let status = response.status();
        let code = status.as_u16();
        if matches!(code, 401 | 403) {
            return Err(OrchestratorError::Unauthorized);
        }
        if code == 404 && template.contains("{id}") {
            return Err(OrchestratorError::NotFound);
        }
        if !status.is_success() {
            return Err(if write && status.is_client_error() {
                OrchestratorError::Rejected {
                    operation,
                    status: code,
                }
            } else {
                unexpected(format!("{operation} returned HTTP {code}"))
            });
        }
        Ok(Sent {
            response,
            operation,
        })
    }

    /// Reads the answer body, failing as soon as it passes `cap` bytes.
    pub(crate) async fn read<T: for<'de> Deserialize<'de>>(
        &self,
        sent: Sent,
        cap: usize,
    ) -> Result<T> {
        let body = self
            .read_capped(sent.response, &sent.operation, cap)
            .await
            .map_err(flatten)?;
        decode(&body, &sent.operation)
    }

    /// Like [`Self::read`], but a body over `cap` is `Ok(None)` instead of an error, so the caller
    /// can skip that one record.
    pub(crate) async fn read_unless_too_large<T: for<'de> Deserialize<'de>>(
        &self,
        sent: Sent,
        cap: usize,
    ) -> Result<Option<T>> {
        match self.read_capped(sent.response, &sent.operation, cap).await {
            Ok(body) => decode(&body, &sent.operation).map(Some),
            Err(Failure::TooLarge(_)) => Ok(None),
            Err(other) => Err(flatten(other)),
        }
    }

    async fn list<T: for<'de> Deserialize<'de>>(&self, template: &str) -> Result<T> {
        let sent = self.call(Method::GET, template, template, None).await?;
        self.read(sent, MAX_LIST_BYTES).await
    }

    /// A write whose answer carries only the new ID.
    async fn create(&self, template: &str, body: Vec<u8>) -> Result<RemoteId> {
        let sent = self
            .call(Method::POST, template, template, Some(body))
            .await?;
        let created: Created = self.read(sent, MAX_BODY_BYTES).await?;
        remote(&created.id)
    }

    /// Non-archived agents; also remembers them so `update_agent` can send only the differences.
    async fn live_agents(&self) -> Result<Vec<LiveAgent>> {
        let rows: Vec<AgentRow> = self.list(AGENTS).await?;
        let mut agents = Vec::new();
        let mut known = HashMap::new();
        for row in rows.into_iter().filter(|row| row.archived_at.is_none()) {
            let agent = LiveAgent {
                id: remote(&row.id)?,
                name: row.name,
                description: row.description.unwrap_or_default(),
                instructions: row.instructions.unwrap_or_default(),
                runtime_id: remote(&row.runtime_id)?,
                // An empty model is the runtime's default: no model.
                model: row.model.filter(|model| !model.is_empty()),
            };
            known.insert(row.id, spec_of(&agent));
            agents.push(agent);
        }
        *self.agents.lock().unwrap_or_else(PoisonError::into_inner) = known;
        Ok(agents)
    }

    async fn live_workflows(&self) -> Result<Vec<LiveWorkflow>> {
        let rows: WorkflowRows = self.list(WORKFLOWS).await?;
        let mut workflows = Vec::new();
        for row in rows.workflows {
            workflows.push(LiveWorkflow {
                id: remote(&row.id)?,
                name: row.name,
                description: row.description.unwrap_or_default(),
                is_default: row.is_default,
                project_ids: row
                    .project_ids
                    .unwrap_or_default()
                    .iter()
                    .map(|id| remote(id))
                    .collect::<Result<_>>()?,
                steps: row
                    .steps
                    .into_iter()
                    .map(step_from)
                    .collect::<Result<_>>()?,
            });
        }
        Ok(workflows)
    }

    /// `GET /api/runtimes`, mapped; what `snapshot` and `Orchestrator::runtimes` return.
    pub(crate) async fn live_runtimes(&self) -> Result<Vec<LiveRuntime>> {
        let rows: Vec<RuntimeRow> = self.list(RUNTIMES).await?;
        let mut runtimes = Vec::new();
        for row in rows {
            let display_name = row
                .custom_name
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| row.name.clone());
            runtimes.push(LiveRuntime {
                id: remote(&row.id)?,
                daemon_id: row.daemon_id.unwrap_or_default(),
                name: row.name,
                display_name,
                provider: row.provider,
                local: row.runtime_mode == "local",
                online: row.status == "online",
            });
        }
        Ok(runtimes)
    }

    async fn live_projects(&self) -> Result<Vec<LiveProject>> {
        let rows: ProjectRows = self.list(PROJECTS).await?;
        let mut projects = Vec::new();
        for row in rows
            .projects
            .into_iter()
            .filter(|row| row.archived_at.is_none())
        {
            projects.push(LiveProject {
                id: remote(&row.id)?,
                title: row.title,
                workflow_id: row.workflow_id.as_deref().map(remote).transpose()?,
            });
        }
        Ok(projects)
    }

    pub(crate) async fn workspace_row(&self) -> Result<WorkspaceRow> {
        let rows: Vec<WorkspaceRow> = self.list(WORKSPACES).await?;
        rows.into_iter()
            .find(|row| row.slug == self.workspace)
            .ok_or_else(|| OrchestratorError::WorkspaceNotFound(self.workspace.clone()))
    }
}

#[async_trait]
impl OrchestratorSync for MulticaOrchestrator {
    async fn snapshot(&self) -> Result<LiveWorkspace> {
        let workspace = self.workspace_row().await?;
        let workspace_id = workspace
            .id
            .ok_or_else(|| unexpected("GET /api/workspaces returned a workspace without an ID"))?;
        let mut registry = Vec::new();
        for raw in workspace.repos.unwrap_or_default() {
            let entry: RepoUrl = decode(raw.get().as_bytes(), "GET /api/workspaces")?;
            registry.push(RegistryEntry {
                url: entry.url,
                raw: raw.get().to_owned(),
            });
        }

        let statuses: StatusRows = self.list(STATUSES).await?;
        let runtimes = self.live_runtimes().await?;

        let agents = self.live_agents().await?;
        let workflows = self.live_workflows().await?;
        let projects = self.live_projects().await?;
        let statuses: Vec<String> = statuses.statuses.into_iter().map(|s| s.key).collect();
        let retired_status_issues = self.issues_in_retired(&statuses, &projects).await?;

        Ok(LiveWorkspace {
            retired_status_issues,
            workspace_id,
            statuses,
            registry,
            runtimes,
            agents,
            workflows,
            projects,
        })
    }

    async fn project_repos(&self, project: &RemoteId) -> Result<Vec<LiveResource>> {
        let path = fill(RESOURCES, &[project])?;
        let sent = self.call(Method::GET, RESOURCES, &path, None).await?;
        let rows: ResourceRows = self.read(sent, MAX_LIST_BYTES).await?;
        let mut resources = Vec::new();
        for row in rows.resources {
            if row.resource_type != "github_repo" {
                continue;
            }
            if let Some(url) = row.resource_ref.and_then(|reference| reference.url) {
                resources.push(LiveResource {
                    id: remote(&row.id)?,
                    url,
                });
            }
        }
        Ok(resources)
    }

    async fn create_status(&self, status: &NewStatus) -> Result<()> {
        let body = encode(&json!({
            "key": status.key,
            "name": status.name,
            "category": status.category,
            "color": status.color,
        }))?;
        self.call(Method::POST, STATUSES, STATUSES, Some(body))
            .await
            .map(drop)
    }

    async fn set_registry(&self, entries: &[RegistryWrite]) -> Result<()> {
        let mut items = Vec::with_capacity(entries.len());
        for entry in entries {
            items.push(match entry {
                RegistryWrite::Keep(kept) => {
                    let raw: Box<RawValue> = serde_json::from_str(&kept.raw).map_err(|_| {
                        unexpected("a registry entry is not JSON; nothing was sent")
                    })?;
                    if !raw.get().starts_with('{') {
                        return Err(unexpected(
                            "a registry entry is not an object; nothing was sent",
                        ));
                    }
                    raw.get().to_owned()
                }
                RegistryWrite::Add(url) => serde_json::to_string(&json!({"url": url}))
                    .map_err(|_| unexpected("bad URL"))?,
            });
        }
        let id = remote(&self.workspace_row().await?.id.ok_or_else(|| {
            unexpected("GET /api/workspaces returned a workspace without an ID")
        })?)?;
        let path = fill(WORKSPACE, &[&id])?;
        let body = format!("{{\"repos\":[{}]}}", items.join(",")).into_bytes();
        self.call(Method::PATCH, WORKSPACE, &path, Some(body))
            .await
            .map(drop)
    }

    async fn create_agent(&self, agent: &AgentSpec) -> Result<RemoteId> {
        let mut body = json!({
            "name": agent.name,
            "description": agent.description,
            "instructions": agent.instructions,
            "runtime_id": uuid(&agent.runtime_id)?,
            "visibility": "workspace",
            "max_concurrent_tasks": 1,
        });
        // The model is sent only when the agent profile sets one.
        if let Some(model) = &agent.model {
            body["model"] = json!(model);
        }
        let body = encode(&body)?;
        self.create(AGENTS, body).await
    }

    async fn update_agent(&self, id: &RemoteId, agent: &AgentSpec) -> Result<()> {
        let path = fill(AGENT, &[id])?;
        let known = self
            .agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id.as_str())
            .cloned();
        let differs = |old: Option<&String>, new: &String| old != Some(new);
        let mut body = Map::new();
        if differs(known.as_ref().map(|k| &k.name), &agent.name) {
            body.insert("name".into(), json!(agent.name));
        }
        if differs(known.as_ref().map(|k| &k.description), &agent.description) {
            body.insert("description".into(), json!(agent.description));
        }
        if differs(known.as_ref().map(|k| &k.instructions), &agent.instructions) {
            body.insert("instructions".into(), json!(agent.instructions));
        }
        if known.as_ref().map(|k| &k.runtime_id) != Some(&agent.runtime_id) {
            body.insert("runtime_id".into(), json!(uuid(&agent.runtime_id)?));
        }
        // Only a model the profile sets is sent, and only when it differs: a profile without one never
        // clears the model somebody set by hand.
        if let Some(model) = &agent.model
            && known.as_ref().and_then(|k| k.model.as_ref()) != Some(model)
        {
            body.insert("model".into(), json!(model));
        }
        if body.is_empty() {
            return Ok(());
        }
        self.call(
            Method::PUT,
            AGENT,
            &path,
            Some(encode(&Value::Object(body))?),
        )
        .await?;
        self.agents
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id.as_str().to_owned(), agent.clone());
        Ok(())
    }

    async fn archive_agent(&self, id: &RemoteId) -> Result<()> {
        let path = fill(AGENT_ARCHIVE, &[id])?;
        self.call(Method::POST, AGENT_ARCHIVE, &path, None)
            .await
            .map(drop)
    }

    async fn create_workflow(&self, workflow: &WorkflowSpec) -> Result<RemoteId> {
        self.create(WORKFLOWS, workflow_body(workflow)?).await
    }

    async fn update_workflow(&self, id: &RemoteId, workflow: &WorkflowSpec) -> Result<()> {
        let path = fill(WORKFLOW, &[id])?;
        self.call(
            Method::PATCH,
            WORKFLOW,
            &path,
            Some(workflow_body(workflow)?),
        )
        .await
        .map(drop)
    }

    async fn create_project(&self, project: &ProjectSpec) -> Result<RemoteId> {
        let resources: Vec<Value> = project.repos.iter().map(|url| repo_resource(url)).collect();
        let body = encode(&json!({
            "title": project.title,
            "workflow_id": uuid(&project.workflow_id)?,
            "resources": resources,
        }))?;
        self.create(PROJECTS, body).await
    }

    async fn update_project_title(&self, id: &RemoteId, title: &str) -> Result<()> {
        let path = fill(PROJECT, &[id])?;
        let body = encode(&json!({"title": title}))?;
        self.call(Method::PUT, PROJECT, &path, Some(body))
            .await
            .map(drop)
    }

    async fn set_project_workflow(&self, id: &RemoteId, workflow: &RemoteId) -> Result<()> {
        let path = fill(PROJECT_WORKFLOW, &[id])?;
        let body = encode(&json!({"workflow_id": uuid(workflow)?}))?;
        self.call(Method::POST, PROJECT_WORKFLOW, &path, Some(body))
            .await
            .map(drop)
    }

    async fn add_project_repo(&self, id: &RemoteId, url: &str) -> Result<()> {
        let path = fill(RESOURCES, &[id])?;
        let body = encode(&repo_resource(url))?;
        self.call(Method::POST, RESOURCES, &path, Some(body))
            .await
            .map(drop)
    }

    async fn remove_project_resource(&self, project: &RemoteId, resource: &RemoteId) -> Result<()> {
        let path = fill(RESOURCE, &[project, resource])?;
        self.call(Method::DELETE, RESOURCE, &path, None)
            .await
            .map(drop)
    }

    async fn archive_project(&self, id: &RemoteId) -> Result<()> {
        let path = fill(PROJECT_ARCHIVE, &[id])?;
        self.call(Method::POST, PROJECT_ARCHIVE, &path, None)
            .await
            .map(drop)
    }
}

fn spec_of(agent: &LiveAgent) -> AgentSpec {
    AgentSpec {
        name: agent.name.clone(),
        description: agent.description.clone(),
        instructions: agent.instructions.clone(),
        runtime_id: agent.runtime_id.clone(),
        model: agent.model.clone(),
    }
}
