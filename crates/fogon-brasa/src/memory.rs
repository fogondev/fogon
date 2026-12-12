//! Brasa's memory for the runs of a project, on the orchestrator's side (D128).

use std::collections::BTreeSet;
use std::sync::Arc;

use async_trait::async_trait;
use brasa_core::application::{BrasaError, CloseTask, Lesson, LessonLink};
use brasa_core::domain::{
    AgentId, ContextPack, ContextRequest, IdError, ProfileId, SpaceId, TaskId, render_pack,
};
use brasa_mcp::{AgentMemory, BrasaServer, Host, HostError, Identity, Settings};
use fogon_core::work::application::{MemoryPacks, WorkError};
use fogon_core::work::domain::{AgentName, DEFAULT_WORKSPACE, Message, Ticket, agent_of};
use fogon_core::work::runtime::{ToolCall, ToolReply};
use serde_json::Value;

use crate::work_tools::MemoryTools;

/// The one Brasa profile every agent of a project shares (harness v2, S2). Memory is the
/// project's: the space names it, and no agent splits it.
pub const PROJECT_PROFILE: &str = fogon_core::factory::application::MEMORY_PROFILE;

/// The most tokens a context pack may use.
const PACK_BUDGET_TOKENS: usize = 6_000;

/// The share of the budget the agent's own space may take: one part in this many. The agent
/// space is read first, up to that share; what it leaves unused goes to the project space, so
/// the pack never exceeds [`PACK_BUDGET_TOKENS`] and a run whose agent has no memory gets the
/// whole budget for the project, exactly as before agent spaces existed (D146). The unused part
/// of the project's budget does not flow back: the project's memory is what the run is about.
const AGENT_SHARE_PARTS: usize = 4;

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

    /// The default agent of `project` (the one its tickets get when they name none), or none.
    ///
    /// # Errors
    /// When the answer cannot be read.
    async fn default_agent_of(&self, project: &str) -> Result<Option<String>, String>;

    /// The names of every project of `workspace`.
    ///
    /// # Errors
    /// When the answer cannot be read.
    async fn projects_in(&self, workspace: &str) -> Result<Vec<String>, String>;
}

/// What the host knows about one call: who, which ticket, whether the run is tainted.
struct RunHost {
    workspace: String,
    identity: Identity,
    ticket: String,
    tainted: bool,
    /// The space of the agent the run belongs to, when it has one (D146).
    agent_space: Option<SpaceId>,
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

    async fn agent_space(&self) -> Result<SpaceId, HostError> {
        self.agent_space.clone().ok_or_else(|| {
            HostError("this run belongs to no agent, so there is no agent memory".to_owned())
        })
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
        let identity = project_identity(&workspace, &ticket.project).map_err(|e| e.to_string())?;
        // The run fixes the agent, and with it the space; the call never names either (D107).
        let agent_space = match self.agent_of_run(ticket).await? {
            Some(agent) => {
                Some(agent_space(&workspace, agent.as_str()).map_err(|e| e.to_string())?)
            }
            None => None,
        };
        Ok(RunHost {
            workspace,
            identity,
            ticket: ticket.key.to_string(),
            tainted: self.network.contains(&ticket.project),
            agent_space,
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

/// `pack` with every item's label opened by `prefix`, so the model can tell whose memory it is.
fn tagged(mut pack: ContextPack, prefix: &str) -> ContextPack {
    for item in &mut pack.items {
        item.label = format!("{prefix} {}", item.label);
    }
    pack
}

/// The packs one after the other in the order given: items and pointers kept in each pack's own
/// order, the tokens added up, `budget_tokens` the total the packs shared. Never re-ranks, so a
/// single pack comes out as it went in.
fn joined(packs: Vec<ContextPack>, budget_tokens: usize) -> ContextPack {
    let mut out = ContextPack {
        budget_tokens,
        ..ContextPack::default()
    };
    for pack in packs {
        out.used_tokens += pack.used_tokens;
        out.items.extend(pack.items);
        out.pointers.extend(pack.pointers);
    }
    out
}

impl BrasaTools {
    /// The pack of one space with at most `budget` tokens.
    async fn space_pack(
        &self,
        space: SpaceId,
        task: Option<TaskId>,
        query: &str,
        budget: usize,
    ) -> Result<ContextPack, String> {
        let request = ContextRequest {
            space,
            profile: ProfileId::new(PROJECT_PROFILE).map_err(|e| e.to_string())?,
            task,
            query: query.to_owned(),
            budget_tokens: budget,
            since: None,
        };
        self.memory
            .context_pack(&request)
            .await
            .map_err(|e| e.to_string())
    }

    /// The agent the run of `ticket` belongs to: the one the ticket names, else the default of
    /// its project (the same rule that picks who works on it); none when there is neither.
    async fn agent_of_run(&self, ticket: &Ticket) -> Result<Option<AgentName>, String> {
        let default = match (&ticket.agent, &self.workspaces) {
            (None, Some(workspaces)) => workspaces.default_agent_of(&ticket.project).await?,
            _ => None,
        };
        let default = default
            .as_deref()
            .map(AgentName::new)
            .transpose()
            .map_err(|e| e.to_string())?;
        Ok(agent_of(ticket, default.as_ref()))
    }

    /// The context pack of a workspace-level agent: its own space, then every project space of
    /// `workspace` (alphabetical), read-only, within one `budget`. The agent space takes at most
    /// its share (a quarter of the budget at most); the projects split what is left one after the
    /// other, each taking an equal part of what remains so that what one leaves unused flows to
    /// the next. No space of another workspace or another agent is ever read.
    ///
    /// Not wired yet: no run is workspace-level until workspace tickets exist (T7.3 calls this
    /// for them). Nothing here writes.
    ///
    /// # Errors
    /// When a name is not a valid space or Brasa cannot be read.
    pub async fn workspace_pack(
        &self,
        workspace: &str,
        agent: &str,
        query: &str,
        budget: usize,
    ) -> Result<ContextPack, String> {
        let agent_pack = self
            .space_pack(
                agent_space(workspace, agent).map_err(|e| e.to_string())?,
                None,
                query,
                budget / AGENT_SHARE_PARTS,
            )
            .await?;
        let mut left = budget - agent_pack.used_tokens;
        let mut packs = vec![tagged(agent_pack, &format!("[agent {agent}]"))];
        let Some(workspaces) = &self.workspaces else {
            return Ok(joined(packs, budget));
        };
        let mut projects = workspaces.projects_in(workspace).await?;
        projects.sort();
        projects.dedup();
        let count = projects.len();
        for (index, project) in projects.into_iter().enumerate() {
            let share = left / (count - index);
            let pack = self
                .space_pack(
                    project_space(workspace, &project).map_err(|e| e.to_string())?,
                    None,
                    query,
                    share,
                )
                .await?;
            left -= pack.used_tokens;
            packs.push(tagged(pack, &format!("[{project}]")));
        }
        Ok(joined(packs, budget))
    }
}

#[async_trait]
impl MemoryPacks for BrasaTools {
    async fn pack(
        &self,
        ticket: &Ticket,
        new_messages: &[Message],
    ) -> Result<Option<String>, WorkError> {
        let unavailable = WorkError::Unavailable;
        let host = self.host(ticket).await.map_err(unavailable)?;
        let query = new_messages
            .iter()
            .map(|m| m.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
            .chars()
            .take(500)
            .collect::<String>();
        let task = TaskId::new(&host.ticket).map_err(|e| unavailable(e.to_string()))?;
        // The agent space first, up to its share; the project gets what it leaves (D146).
        let agent = self.agent_of_run(ticket).await.map_err(unavailable)?;
        let agent_pack = match &agent {
            Some(agent) => {
                let space = agent_space(&host.workspace, agent.as_str())
                    .map_err(|e| unavailable(e.to_string()))?;
                self.space_pack(space, None, &query, PACK_BUDGET_TOKENS / AGENT_SHARE_PARTS)
                    .await
                    .map_err(unavailable)?
            }
            None => ContextPack::default(),
        };
        let project_pack = self
            .space_pack(
                host.identity.space.clone(),
                Some(task),
                &query,
                PACK_BUDGET_TOKENS - agent_pack.used_tokens,
            )
            .await
            .map_err(unavailable)?;
        let heading = match &agent {
            Some(agent) if !agent_pack.items.is_empty() || !agent_pack.pointers.is_empty() => {
                format!(
                    "The memory of {} and of the agent {agent} for {}",
                    host.identity.space, host.ticket
                )
            }
            _ => format!("The memory of {} for {}", host.identity.space, host.ticket),
        };
        let pack = match &agent {
            Some(agent) => joined(
                vec![
                    project_pack,
                    tagged(agent_pack, &format!("[agent {agent}]")),
                ],
                PACK_BUDGET_TOKENS,
            ),
            None => project_pack,
        };
        Ok(Some(format!(
            "{heading} (D64). Call `context_pack` with a query to rank earlier lessons for what you are about to do, and `recall` for the pointers.\n\n{}",
            render_pack(&pack)
        )))
    }
}

/// A proposal for an agent's memory that waits for a person.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingProposal {
    /// Its id, for approving or rejecting it.
    pub id: i64,
    /// The agent whose memory it would join.
    pub agent: String,
    /// The proposed text.
    pub text: String,
    /// The ticket of the run it came from.
    pub ticket: Option<String>,
    /// When it was proposed, in Unix seconds.
    pub created_at: i64,
}

/// Why a decision on a proposal failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ReviewError {
    /// No such proposal waits for that agent: it was decided already, or never existed.
    #[error("no such proposal")]
    NotFound,
    /// A name is not valid.
    #[error("{0}")]
    Invalid(String),
    /// Memory could not be read or written.
    #[error("{0}")]
    Unavailable(String),
}

/// What a person does with the proposals for agent memory (D146): the only way into an agent
/// space.
#[async_trait]
pub trait MemoryReview: Send + Sync {
    /// The proposals waiting for `agent` of `workspace`, oldest first.
    ///
    /// # Errors
    /// When a name is invalid or memory cannot be read.
    async fn pending(
        &self,
        workspace: &str,
        agent: &str,
    ) -> Result<Vec<PendingProposal>, ReviewError>;

    /// Approves proposal `id`: it becomes an entry of the agent's space.
    ///
    /// # Errors
    /// [`ReviewError::NotFound`] when it is not waiting for that agent.
    async fn approve(&self, workspace: &str, agent: &str, id: i64) -> Result<(), ReviewError>;

    /// Rejects proposal `id`: it is discarded.
    ///
    /// # Errors
    /// [`ReviewError::NotFound`] when it is not waiting for that agent.
    async fn reject(&self, workspace: &str, agent: &str, id: i64) -> Result<(), ReviewError>;
}

fn review_space(workspace: &str, agent: &str) -> Result<SpaceId, ReviewError> {
    agent_space(workspace, agent).map_err(|e| ReviewError::Invalid(e.to_string()))
}

fn review_error(error: BrasaError) -> ReviewError {
    match error {
        BrasaError::NotFound(_) => ReviewError::NotFound,
        other => ReviewError::Unavailable(other.to_string()),
    }
}

#[async_trait]
impl MemoryReview for BrasaTools {
    async fn pending(
        &self,
        workspace: &str,
        agent: &str,
    ) -> Result<Vec<PendingProposal>, ReviewError> {
        let space = review_space(workspace, agent)?;
        let found = self.memory.proposals(&space).await.map_err(review_error)?;
        Ok(found
            .into_iter()
            .map(|p| PendingProposal {
                id: p.id,
                agent: agent.to_owned(),
                text: p.proposal.text,
                ticket: p.proposal.task.map(|t| t.to_string()),
                created_at: p.proposal.at.unix(),
            })
            .collect())
    }

    async fn approve(&self, workspace: &str, agent: &str, id: i64) -> Result<(), ReviewError> {
        let space = review_space(workspace, agent)?;
        self.memory
            .approve(&space, id)
            .await
            .map(|_| ())
            .map_err(review_error)
    }

    async fn reject(&self, workspace: &str, agent: &str, id: i64) -> Result<(), ReviewError> {
        let space = review_space(workspace, agent)?;
        self.memory.reject(&space, id).await.map_err(review_error)
    }
}

/// Opens `memory.db` at `path` for the person's review of agent proposals: the same file the
/// orchestrator's Brasa writes (one process, one writer at a time through SQLite's own lock).
///
/// # Errors
/// When the database cannot be opened.
pub async fn open_review(path: &std::path::Path) -> Result<Arc<dyn MemoryReview>, String> {
    use brasa_core::Brasa;
    use brasa_core::application::ports::{NoEvidence, SystemClock};
    use brasa_core::domain::Policy;

    let store = brasa_sqlite::SqliteStore::open(path)
        .await
        .map_err(|e| e.to_string())?;
    let brasa = Brasa::new(store, NoEvidence, SystemClock, Policy::default());
    Ok(Arc::new(BrasaTools::new(Arc::new(brasa))))
}
