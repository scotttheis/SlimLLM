//! The MCP protocol side of `slimllm mcp`: server info, resources, prompts, and the tool list
//! and calls filtered by the caller's API-key grants (task 10.4).

use std::sync::Once;

use rmcp::handler::server::tool::ToolCallContext;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, GetPromptRequestParams, GetPromptResponse,
    Implementation, ListPromptsResult, ListResourceTemplatesResult, ListResourcesResult,
    ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
    ServerCapabilities, ServerConfig,
};
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, tool_handler};

use crate::server::SlimServer;
use crate::{MODERN_VERSION, PROTOCOL_VERSION, resources};

/// Logs, once per process, which MCP era the connected client uses.
fn log_first_client(context: &RequestContext<RoleServer>) {
    static LOGGED: Once = Once::new();
    LOGGED.call_once(|| {
        // Only the request's own `_meta` marks a modern client.
        let era = match context.meta.protocol_version() {
            Some(version) if version >= MODERN_VERSION => "modern",
            _ => "legacy",
        };
        let revision = context
            .protocol_version()
            .map_or_else(|| "unknown".to_owned(), |v| v.as_str().to_owned());
        let client = context.client_info().map_or_else(
            || "unknown".to_owned(),
            |info| format!("{}/{}", info.name, info.version),
        );
        tracing::info!(era, revision, client, "MCP client connected");
    });
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for SlimServer {
    fn get_info(&self) -> ServerConfig {
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources()
            .enable_prompts()
            .build();
        ServerConfig::new(capabilities)
            .with_protocol_version(PROTOCOL_VERSION)
            .with_server_info(Implementation::new("slimllm", env!("CARGO_PKG_VERSION")))
            .with_instructions(
                "SlimLLM runs local GGUF models on this computer's GPU through llama-server. \
                 Use list_models to see them and chat to ask one.",
            )
    }

    async fn list_resources(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        if crate::http::authorized_key(&context.extensions).is_some() {
            return Ok(ListResourcesResult::with_all_items(Vec::new()));
        }
        Ok(ListResourcesResult::with_all_items(resources::list(
            &self.ctx,
        )))
    }

    async fn list_resource_templates(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        if crate::http::authorized_key(&context.extensions).is_some() {
            return Ok(ListResourceTemplatesResult::with_all_items(Vec::new()));
        }
        Ok(ListResourceTemplatesResult::with_all_items(
            resources::templates(),
        ))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        if crate::http::authorized_key(&context.extensions).is_some() {
            return Err(ErrorData::invalid_request(
                "remote resource access is disabled",
                None,
            ));
        }
        resources::read(&self.ctx, &request.uri)
            .await
            .map(Into::into)
    }

    async fn list_prompts(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListPromptsResult, ErrorData> {
        if crate::http::authorized_key(&context.extensions).is_some() {
            return Ok(ListPromptsResult::with_all_items(Vec::new()));
        }
        Ok(ListPromptsResult::with_all_items(resources::prompts(
            &self.ctx,
        )))
    }

    async fn get_prompt(
        &self,
        request: GetPromptRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetPromptResponse, ErrorData> {
        if crate::http::authorized_key(&context.extensions).is_some() {
            return Err(ErrorData::invalid_request(
                "remote prompt access is disabled",
                None,
            ));
        }
        resources::get_prompt(&self.ctx, &request.name).map(Into::into)
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        log_first_client(&context);
        // `list_all` returns the tools sorted by name, and `retain` keeps that order.
        let mut tools = self.tool_router.list_all();
        if crate::http::over_http(&context.extensions) {
            tools.retain(|tool| !crate::http::LOCAL_ONLY_TOOLS.contains(&tool.name.as_ref()));
        }
        if let Some(key) = crate::http::authorized_key(&context.extensions) {
            tools.retain(|tool| {
                key.allowed_tools.contains(tool.name.as_ref())
                    && !crate::http::NOT_FOR_REMOTE_KEYS.contains(&tool.name.as_ref())
            });
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if let Some(key) = crate::http::authorized_key(&context.extensions) {
            if !key.allowed_tools.contains(request.name.as_ref()) {
                return Err(ErrorData::invalid_request(
                    format!("API key is not granted the '{}' tool", request.name),
                    None,
                ));
            }
            if crate::http::NOT_FOR_REMOTE_KEYS.contains(&request.name.as_ref()) {
                return Err(ErrorData::invalid_request(
                    format!(
                        "'{}' is not available to remote keys: manage keys on this computer \
                         with `slimllm token`",
                        request.name
                    ),
                    None,
                ));
            }
        }
        let tool_call = ToolCallContext::new(self, request, context);
        self.tool_router.call(tool_call).await
    }
}
