//! Brasa's memory for the runs of a project, on the orchestrator's side (D128).

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use brasa_core::application::{CloseTask, Lesson, LessonLink};
use brasa_core::domain::{ContextRequest, IdError, TaskId, render_pack};
use brasa_mcp::{AgentMemory, BrasaServer, Host, HostError, Identity, Settings};
use fogon_core::work::application::{MemoryPacks, WorkError};
use fogon_core::work::domain::{Message, Ticket};
use fogon_core::work::runtime::{ToolCall, ToolReply};
use serde_json::Value;

use crate::work_tools::MemoryTools;

/// The one Brasa profile every agent of a project shares (harness v2, S2). Memory is the
/// project's: the space names it, and no agent splits it.
pub const PROJECT_PROFILE: &str = fogon_core::factory::application::MEMORY_PROFILE;

/// The most tokens a context pack may use.
const PACK_BUDGET_TOKENS: usize = 6_000;

/// The identity of the agent of `project`: space `<project>`, the shared [`PROJECT_PROFILE`].
///
/// # Errors
/// When `project` is not a valid Brasa identity.
pub fn project_identity(project: &str) -> Result<Identity, IdError> {
    Identity::new(project, PROJECT_PROFILE, project)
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
}

impl BrasaTools {
    /// Brasa over `memory`; no project reads outside text.
    #[must_use]
    pub fn new(memory: Arc<dyn AgentMemory>) -> Self {
        Self {
            memory,
            network: BTreeSet::new(),
        }
    }

    /// Marks the projects whose agents have the network (their runs count as tainted).
    #[must_use]
    pub fn reading_outside(mut self, projects: impl IntoIterator<Item = String>) -> Self {
        self.network = projects.into_iter().collect();
        self
    }

    fn host(&self, ticket: &Ticket) -> Result<RunHost, String> {
        Ok(RunHost {
            identity: project_identity(&ticket.project).map_err(|e| e.to_string())?,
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
        let arguments = match serde_json::from_str::<Value>(&call.arguments) {
            Ok(Value::Object(map)) => map,
            Ok(_) | Err(_) => {
                return Some(ToolReply {
                    content: "the arguments of a tool are a JSON object".to_owned(),
                    is_error: true,
                });
            }
        };
        let host = match self.host(ticket) {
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
        let host = self.host(ticket)?;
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
        let host = self.host(ticket).map_err(WorkError::Unavailable)?;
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
