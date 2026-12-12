//! Brasa's memory for the runs of a project, on the orchestrator's side (D128).

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use brasa_core::application::{CloseTask, Lesson, LessonLink};
use brasa_core::domain::{
    AgentId, ContextRequest, IdError, ProfileId, SpaceId, TaskId, render_pack,
};
use brasa_mcp::{AgentMemory, BrasaServer, Host, HostError, Identity, Settings};
use fogon_core::work::application::{MemoryPacks, WorkError};
use fogon_core::work::domain::{DEFAULT_WORKSPACE, Message, Ticket};
use fogon_core::work::runtime::{ToolCall, ToolReply};
use serde_json::Value;

use crate::work_tools::MemoryTools;

/// The one Brasa profile every agent of a project shares (harness v2, S2). Memory is the
/// project's: the space names it, and no agent splits it.
pub const PROJECT_PROFILE: &str = fogon_core::factory::application::MEMORY_PROFILE;

/// The most tokens a context pack may use.
const PACK_BUDGET_TOKENS: usize = 6_000;

/// The segment that opens the agent spaces of a workspace (D146).
///
/// A project space is `<workspace>/<project>` (two segments) and an agent space is
/// `<workspace>/agents/<agent>` (three), so they can never be the same string, not even for a
/// project called `agents`: that project's space is `<workspace>/agents`, never a prefix match
/// of an agent's.
const AGENTS_SEGMENT: &str = "agents";

/// The Brasa space of the memory of `project` in `workspace`: `<workspace>/<project>`.
///
/// # Errors
/// When the result is not a valid Brasa space.
pub fn project_space(workspace: &str, project: &str) -> Result<SpaceId, IdError> {
    SpaceId::new(format!(
        "{}/{}",
        one_segment(workspace)?,
        one_segment(project)?
    ))
}

/// The Brasa space of the memory of `agent` in `workspace`: `<workspace>/agents/<agent>`.
///
/// # Errors
/// When the result is not a valid Brasa space.
pub fn agent_space(workspace: &str, agent: &str) -> Result<SpaceId, IdError> {
    SpaceId::new(format!(
        "{}/{AGENTS_SEGMENT}/{}",
        one_segment(workspace)?,
        one_segment(agent)?
    ))
}

/// `name` as one segment of a space: a `/` inside it would shift the segments and could make a
/// project space look like an agent's.
fn one_segment(name: &str) -> Result<&str, IdError> {
    if name.contains('/') {
        return Err(IdError {
            kind: "space",
            value: name.to_owned(),
            rule: "a name inside a space has no '/'",
        });
    }
    Ok(name)
}

/// The identity of the agent of `project` in `workspace`: space `<workspace>/<project>`, the
/// shared [`PROJECT_PROFILE`].
///
/// # Errors
/// When a name is not a valid Brasa identity.
pub fn project_identity(workspace: &str, project: &str) -> Result<Identity, IdError> {
    Ok(Identity {
        space: project_space(workspace, project)?,
        profile: ProfileId::new(PROJECT_PROFILE)?,
        agent: AgentId::new(project)?,
    })
}

/// Which workspace a project belongs to: the run fixes the space (D107), and the ticket only
/// names its project.
#[async_trait]
pub trait ProjectWorkspaces: Send + Sync {
    /// The workspace of `project`, or none when it is unknown.
    ///
    /// # Errors
    /// When the answer cannot be read.
    async fn workspace_of(&self, project: &str) -> Result<Option<String>, String>;
}

/// What the host knows about one call: who, which ticket, whether the run is tainted.
struct RunHost {
    identity: Identity,
    ticket: String,
    tainted: bool,
}

#[async_trait]
impl Host for RunHost {
    fn identity(&self) -> &Identity {
        &self.identity
    }

    async fn task(&self, claimed: &str) -> Result<TaskId, HostError> {
        if !names(claimed.trim(), &self.ticket) {
            return Err(HostError(format!(
                "this run works on {}, not on {claimed}",
                self.ticket
            )));
        }
        TaskId::new(&self.ticket).map_err(|e| HostError(e.to_string()))
    }

    async fn tainted(&self) -> Result<bool, HostError> {
        Ok(self.tainted)
    }
}

/// Whether `claimed` names the ticket `key`: the key itself, or `<project>/<key>`.
fn names(claimed: &str, key: &str) -> bool {
    claimed == key
        || claimed
            .rsplit_once('/')
            .is_some_and(|(project, rest)| !project.is_empty() && rest == key)
}

/// Brasa as the orchestrator hosts it.
#[derive(Clone)]
pub struct BrasaTools {
    memory: Arc<dyn AgentMemory>,
    /// Projects whose agent reads text from outside the workspace (D67): their runs are tainted.
    network: BTreeSet<String>,
    /// Where each project lives; without it every project is in the default workspace.
    workspaces: Option<Arc<dyn ProjectWorkspaces>>,
}

impl BrasaTools {
    /// Brasa over `memory`; no project reads outside text.
    #[must_use]
    pub fn new(memory: Arc<dyn AgentMemory>) -> Self {
        Self {
            memory,
            network: BTreeSet::new(),
            workspaces: None,
        }
    }

    /// Resolves the workspace of each project (the first segment of its space).
    #[must_use]
    pub fn in_workspaces(mut self, workspaces: Arc<dyn ProjectWorkspaces>) -> Self {
        self.workspaces = Some(workspaces);
        self
    }

    /// Marks the projects whose agents have the network (their runs count as tainted).
    #[must_use]
    pub fn reading_outside(mut self, projects: impl IntoIterator<Item = String>) -> Self {
        self.network = projects.into_iter().collect();
        self
    }

    async fn host(&self, ticket: &Ticket) -> Result<RunHost, String> {
        let workspace = match &self.workspaces {
            Some(workspaces) => workspaces
                .workspace_of(&ticket.project)
                .await?
                .ok_or_else(|| format!("the project {} is not known", ticket.project))?,
            None => DEFAULT_WORKSPACE.to_owned(),
        };
        Ok(RunHost {
            identity: project_identity(&workspace, &ticket.project).map_err(|e| e.to_string())?,
            ticket: ticket.key.to_string(),
            tainted: self.network.contains(&ticket.project),
        })
    }
}

fn text_of(result: &rmcp::model::CallToolResult) -> String {
    result
        .content
        .iter()
        .filter_map(|block| block.as_text().map(|t| t.text.clone()))
        .collect::<Vec<_>>()
        .join("\n")
}

#[async_trait]
impl MemoryTools for BrasaTools {
    async fn call(&self, ticket: &Ticket, call: &ToolCall) -> Option<ToolReply> {
        let Ok(Value::Object(arguments)) = serde_json::from_str::<Value>(&call.arguments) else {
            return Some(ToolReply {
                content: "the arguments of a tool are a JSON object".to_owned(),
                is_error: true,
            });
        };
        let host = match self.host(ticket).await {
            Ok(host) => host,
            Err(reason) => {
                return Some(ToolReply {
                    content: reason,
                    is_error: true,
                });
            }
        };
        let server = BrasaServer::new(
            self.memory.clone(),
            Arc::new(host),
            Settings {
                name: "fogon-memory".to_owned(),
                budget_tokens: PACK_BUDGET_TOKENS,
            },
        );
        let result = server.call_by_name(&call.tool, arguments).await?;
        Some(ToolReply {
            content: text_of(&result),
            is_error: result.is_error.unwrap_or(false),
        })
    }

    async fn propose(&self, ticket: &Ticket, reflection: &str) -> Result<(), String> {
        let host = self.host(ticket).await?;
        let task = TaskId::new(&host.ticket).map_err(|e| e.to_string())?;
        let outcomes = self
            .memory
            .outcomes(&task)
            .await
            .map_err(|e| e.to_string())?;
        let lesson = Lesson {
            text: reflection.trim().chars().take(600).collect(),
            outcomes: outcomes.iter().map(|o| o.id.clone()).collect(),
            link: LessonLink::New,
        };
        self.memory
            .close_task(CloseTask {
                space: host.identity.space.clone(),
                profile: host.identity.profile.clone(),
                agent: host.identity.agent.clone(),
                task,
                lessons: vec![lesson],
                tainted: host.tainted,
            })
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[async_trait]
impl MemoryPacks for BrasaTools {
    async fn pack(
        &self,
        ticket: &Ticket,
        new_messages: &[Message],
    ) -> Result<Option<String>, WorkError> {
        let host = self.host(ticket).await.map_err(WorkError::Unavailable)?;
        let query = new_messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(500)
            .collect::<String>();
        let request = ContextRequest {
            space: host.identity.space.clone(),
            profile: host.identity.profile.clone(),
            task: Some(
                TaskId::new(&host.ticket).map_err(|e| WorkError::Unavailable(e.to_string()))?,
            ),
            query,
            budget_tokens: PACK_BUDGET_TOKENS,
            since: None,
        };
        let pack = self
            .memory
            .context_pack(&request)
            .await
            .map_err(|e| WorkError::Unavailable(e.to_string()))?;
        Ok(Some(format!(
            "The memory of {} for {} (D64). Call `context_pack` with a query to rank earlier lessons for what you are about to do, and `recall` for the pointers.\n\n{}",
            host.identity.space,
            host.ticket,
            render_pack(&pack)
        )))
    }
}
