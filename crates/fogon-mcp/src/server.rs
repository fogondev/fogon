//! The `rmcp` server: the tools of the contract `fogon-memory-mcp.yaml`, acting on one role.

use std::fmt::Write;
use std::sync::Arc;

use fogon_core::memory::application::{
    MemoryError, MemoryPort, pending_proposals, propose_memory, recall_memory,
};
use fogon_core::memory::domain::{
    ChangeKind, Hit, MemoryScope, ProposalDraft, ProposalId, ProposalStamp, ProposalSummary, RoleId,
};
use fogon_core::shared::domain::{Name, format_rfc3339};
use rmcp::handler::server::common::schema_for_type;
use rmcp::handler::server::router::tool::ToolRouter;
use rmcp::handler::server::tool::parse_json_object;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{
    CallToolResult, ContentBlock, Implementation, JsonObject, ServerCapabilities, ServerConfig,
};
use rmcp::schemars::JsonSchema;
use rmcp::{ServerHandler, tool, tool_handler, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};

/// Scope names as the agent writes them.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(crate = "rmcp::schemars")]
enum ScopeInput {
    Role,
    Project,
}

/// Input of `memory_recall`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
struct RecallInput {
    /// Plain words. Search operators are not supported and are treated as words.
    #[schemars(length(min = 1, max = 500))]
    query: Option<String>,
    #[schemars(
        length(min = 1),
        extend("uniqueItems" = true, "default" = ["role", "project"])
    )]
    scopes: Option<Vec<ScopeInput>>,
    #[schemars(range(min = 1, max = 50), extend("default" = 10))]
    limit: Option<u32>,
}

/// What a proposal does.
#[derive(Debug, Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[schemars(crate = "rmcp::schemars")]
enum KindInput {
    Add,
    Replace,
    Remove,
}

/// Input of `memory_propose`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
struct ProposeInput {
    kind: KindInput,
    /// Required for add and replace; one line, written as a rule.
    #[schemars(length(min = 3, max = 120))]
    title: Option<String>,
    /// Required for add and replace; one to three short lines; no line may start with "#".
    #[schemars(length(min = 1, max = 1000))]
    body: Option<String>,
    /// Required for replace and remove; must be an existing entry of your role.
    #[schemars(length(max = 300))]
    target: Option<String>,
    /// Your reflection; why every agent of your role should know this.
    #[schemars(length(min = 1, max = 2000))]
    reason: String,
    /// `<project>/<issue key>`, for example fogon/FOGO-58.
    #[schemars(regex(pattern = r"^[a-z0-9][a-z0-9._-]{0,63}/[A-Z][A-Z0-9]{0,9}-[0-9]{1,7}$"))]
    task: String,
}

/// Input of `memory_proposals`: none.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[schemars(crate = "rmcp::schemars")]
struct NoInput {}

/// The memory server of one role.
#[derive(Clone)]
pub(crate) struct MemoryServer {
    role: RoleId,
    agent: String,
    memory: Arc<dyn MemoryPort>,
    tool_router: ToolRouter<Self>,
}

impl MemoryServer {
    pub(crate) fn new(role: RoleId, agent: &Name, memory: Arc<dyn MemoryPort>) -> Self {
        Self {
            role,
            agent: agent.to_string(),
            memory,
            tool_router: Self::tool_router(),
        }
    }
}

#[tool_router]
impl MemoryServer {
    /// Search your role's learned memory and this project's memory (.fogon/). Call it at the
    /// start of a task with no query to get every entry of your role memory, then with a query
    /// when you need something specific.
    #[tool(
        name = "memory_recall",
        input_schema = schema_for_type::<RecallInput>()
    )]
    async fn memory_recall(&self, Parameters(arguments): Parameters<JsonObject>) -> CallToolResult {
        let input: RecallInput = match parse_json_object(arguments) {
            Ok(input) => input,
            Err(e) => return failure(&e.message),
        };
        let scopes = input.scopes.map(|list| {
            list.into_iter()
                .map(|s| match s {
                    ScopeInput::Role => MemoryScope::Role,
                    ScopeInput::Project => MemoryScope::Project,
                })
                .collect()
        });
        match recall_memory(&*self.memory, &self.role, input.query, scopes, input.limit).await {
            Ok(recall) => answer(&recall.hits, &recall.notes),
            Err(MemoryError::Invalid(message) | MemoryError::Backend(message)) => failure(&message),
        }
    }

    /// Propose a change to your role's learned memory. Nothing changes until the human
    /// approves it. Propose general lessons that help every agent of your role, not facts
    /// about one task (those belong in .fogon/). Plain visible text only: title, body and
    /// reason are refused if they contain invisible or format characters (Unicode Cf,
    /// default-ignorable code points, private use, noncharacters, planes 4-14), and title and
    /// body are refused if they contain "<!--" or "-->".
    #[tool(
        name = "memory_propose",
        input_schema = schema_for_type::<ProposeInput>()
    )]
    async fn memory_propose(
        &self,
        Parameters(arguments): Parameters<JsonObject>,
    ) -> CallToolResult {
        let input: ProposeInput = match parse_json_object(arguments) {
            Ok(input) => input,
            Err(e) => return failure(&e.message),
        };
        let draft = ProposalDraft {
            kind: match input.kind {
                KindInput::Add => ChangeKind::Add,
                KindInput::Replace => ChangeKind::Replace,
                KindInput::Remove => ChangeKind::Remove,
            },
            title: input.title,
            body: input.body,
            target: input.target,
            reason: input.reason,
            task: input.task,
        };
        let (Ok(id), Some(created_at)) = (
            uuid::Uuid::now_v7().to_string().parse::<ProposalId>(),
            now_rfc3339(),
        ) else {
            return failure("the proposal could not be stamped with an id and a time");
        };
        let stamp = ProposalStamp { id, created_at };
        match propose_memory(&*self.memory, &self.role, &self.agent, stamp, draft).await {
            Ok(summary) => {
                let text = format!(
                    "Proposal {} recorded; waiting for the human's approval.",
                    summary.id
                );
                let mut result = CallToolResult::success(vec![ContentBlock::text(text)]);
                result.structured_content = Some(json!({"proposal": summary_json(&summary)}));
                result
            }
            Err(MemoryError::Invalid(message) | MemoryError::Backend(message)) => failure(&message),
        }
    }

    /// List the pending proposals of your role, so you do not propose the same lesson twice.
    #[tool(
        name = "memory_proposals",
        input_schema = no_input_schema()
    )]
    async fn memory_proposals(
        &self,
        Parameters(arguments): Parameters<JsonObject>,
    ) -> CallToolResult {
        if let Err(e) = parse_json_object::<NoInput>(arguments) {
            return failure(&e.message);
        }
        match pending_proposals(&*self.memory, &self.role).await {
            Ok(list) => {
                let mut markdown = String::new();
                for p in &list {
                    let _ = writeln!(
                        markdown,
                        "- {} {} \"{}\" ({})",
                        p.id,
                        p.kind.as_str(),
                        p.title,
                        p.task
                    );
                }
                if markdown.is_empty() {
                    markdown.push_str("No pending proposals.\n");
                }
                let mut result = CallToolResult::success(vec![ContentBlock::text(markdown)]);
                result.structured_content = Some(json!({
                    "proposals": list.iter().map(summary_json).collect::<Vec<_>>(),
                }));
                result
            }
            Err(MemoryError::Invalid(message) | MemoryError::Backend(message)) => failure(&message),
        }
    }
}

/// The schema of a tool with no arguments, with the empty `properties` the contract writes.
fn no_input_schema() -> Arc<JsonObject> {
    let mut schema = (*schema_for_type::<NoInput>()).clone();
    schema
        .entry("properties")
        .or_insert_with(|| Value::Object(JsonObject::new()));
    Arc::new(schema)
}

fn summary_json(summary: &ProposalSummary) -> Value {
    json!({
        "id": summary.id.to_string(),
        "kind": summary.kind.as_str(),
        "title": summary.title,
        "target": summary.target,
        "agent": summary.agent,
        "task": summary.task,
        "created_at": summary.created_at,
    })
}

/// The current time as RFC 3339 UTC, to the second.
fn now_rfc3339() -> Option<String> {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .and_then(|d| i64::try_from(d.as_millis()).ok())?;
    format_rfc3339(millis)
}

// The macro writes `async fn`s that do not await; it is generated code, not ours.
#[allow(clippy::unused_async_trait_impl)]
#[tool_handler(router = self.tool_router)]
impl ServerHandler for MemoryServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new(
                "fogon-memory",
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(format!(
                "Learned memory of the {} role, for the agent {}.",
                self.role, self.agent
            ))
    }
}

/// An `isError` result with one line of text (contract "errors").
fn failure(message: &str) -> CallToolResult {
    CallToolResult::error(vec![ContentBlock::text(message.to_owned())])
}

/// The hits as structured content and as markdown, one `## <title>` block per hit.
fn answer(hits: &[Hit], notes: &[String]) -> CallToolResult {
    let mut markdown = String::new();
    for hit in hits {
        let _ = write!(markdown, "## {}\nref: {}\n", hit.title, hit.reference);
        if let Some(source) = &hit.source {
            let _ = writeln!(
                markdown,
                "source: {}, {}, {}",
                source.agent, source.task, source.date
            );
        }
        let _ = write!(markdown, "\n{}\n\n", hit.text);
    }
    for note in notes {
        let _ = writeln!(markdown, "note: {note}");
    }
    if markdown.is_empty() {
        markdown.push_str("No entries.\n");
    }
    let mut result = CallToolResult::success(vec![ContentBlock::text(markdown)]);
    result.structured_content = Some(json!({
        "hits": hits.iter().map(hit_json).collect::<Vec<_>>(),
        "notes": notes,
    }));
    result
}

fn hit_json(hit: &Hit) -> Value {
    let scope = match hit.scope {
        MemoryScope::Project => "project",
        MemoryScope::Role | MemoryScope::Episodic => "role",
    };
    let mut value = json!({
        "ref": hit.reference.to_string(),
        "scope": scope,
        "title": hit.title,
        "text": hit.text,
    });
    if let Some(source) = &hit.source {
        value["source"] = json!({
            "agent": source.agent,
            "task": source.task,
            "date": source.date,
        });
    }
    value
}
