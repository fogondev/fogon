//! The MCP server of a project's agent: Brasa's memory tools plus `report_problem` (D103). Brasa
//! stays a library that knows no Fogón crate (D62), so the extra tool is added here: this handler
//! answers it itself and gives every other call to Brasa's server unchanged.

use std::sync::Arc;

use brasa_mcp::BrasaServer;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, ListToolsResult, PaginatedRequestParams, ServerConfig,
    Tool,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler};

use crate::problems::{self, Reporter};

/// Brasa's server and the problem reporter, behind one handler.
#[derive(Clone)]
pub(crate) struct FogonServer {
    memory: BrasaServer,
    reporter: Arc<Reporter>,
}

impl FogonServer {
    pub(crate) fn new(memory: BrasaServer, reporter: Reporter) -> Self {
        Self {
            memory,
            reporter: Arc::new(reporter),
        }
    }
}

impl ServerHandler for FogonServer {
    fn get_info(&self) -> ServerConfig {
        let info = self.memory.get_info();
        let instructions = match info.instructions.clone() {
            Some(text) => format!("{text}\n\n{}", problems::INSTRUCTIONS),
            None => problems::INSTRUCTIONS.to_owned(),
        };
        info.with_instructions(instructions)
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut listed = self.memory.list_tools(request, context).await?;
        listed.tools.push(problems::tool());
        Ok(listed)
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if request.name == problems::TOOL {
            return Ok(self.reporter.call(request.arguments).await.into());
        }
        self.memory.call_tool(request, context).await
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        if name == problems::TOOL {
            return Some(problems::tool());
        }
        self.memory.get_tool(name)
    }
}
