//! The MCP handler: it lists the agent's tools and relays every call to the gateway.

use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};

use crate::gateway::Gateway;
use crate::tools;

/// The name agents and their MCP configuration know the server by.
pub(crate) const SERVER_NAME: &str = "fogon";

/// The relay.
#[derive(Clone)]
pub(crate) struct FogonServer {
    gateway: Gateway,
    tools: Vec<Tool>,
    talk: bool,
}

impl FogonServer {
    /// The server of a run; `talk` is a conversation turn, which lists the read tools only.
    pub(crate) fn new(gateway: Gateway, talk: bool) -> Self {
        Self {
            gateway,
            tools: if talk { tools::talk() } else { tools::all() },
            talk,
        }
    }
}

impl ServerHandler for FogonServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(rmcp::model::Implementation::new(
                SERVER_NAME,
                env!("CARGO_PKG_VERSION"),
            ))
            .with_instructions(if self.talk {
                tools::talk_instructions()
            } else {
                tools::instructions()
            })
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl std::future::Future<Output = Result<ListToolsResult, ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult {
            tools: self.tools.clone(),
            ..ListToolsResult::default()
        }))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        // Only the tools this server lists are relayed: a name the agent invents goes nowhere.
        if !self.tools.iter().any(|tool| tool.name == request.name) {
            return Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                "unknown tool {}",
                request.name
            ))])
            .into());
        }
        let arguments = serde_json::Value::Object(request.arguments.unwrap_or_default());
        let result = match self
            .gateway
            .call(&request.name, &arguments.to_string())
            .await
        {
            Ok(reply) if reply.is_error => {
                CallToolResult::error(vec![ContentBlock::text(reply.content)])
            }
            Ok(reply) => CallToolResult::success(vec![ContentBlock::text(reply.content)]),
            Err(message) => CallToolResult::error(vec![ContentBlock::text(message)]),
        };
        Ok(result.into())
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        self.tools.iter().find(|tool| tool.name == name).cloned()
    }
}
