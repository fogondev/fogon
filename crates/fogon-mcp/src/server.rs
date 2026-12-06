//! The `rmcp` server: the tools of the contract `fogon-memory-mcp.yaml`, acting on one role.

use std::fmt::Write;
use std::sync::Arc;

use fogon_core::memory::application::{MemoryError, MemoryPort, recall_memory};
use fogon_core::memory::domain::{Hit, MemoryScope, RoleId};
use fogon_core::shared::domain::Name;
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
