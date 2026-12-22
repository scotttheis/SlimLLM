//! What SlimLLM does when a connected MCP server sends it something: progress, "my list
//! changed", log messages, and requests for sampling, elicitation and roots (task 6.10;
//! the request logic is in `requests.rs`).

// Logging, sampling and roots are deprecated from revision 2026-07-28 (SEP-2577) but are part
// of 2025-11-25, which SlimLLM speaks, and the plan asks for them (task 6.10).
#![allow(deprecated)]

use std::io::Write as _;
use std::path::PathBuf;
use std::sync::Arc;

use rmcp::model::LoggingMessageNotificationParam;
use rmcp::model::{
    ClientCapabilities, ClientConfig, CreateMessageRequestParams, CreateMessageResult,
    ElicitRequestParams, ElicitResult, ElicitationAction, ElicitationCapability, Implementation,
    ListRootsResult, ProgressNotificationParam, Root, RootsCapabilities, SamplingCapability,
};
use rmcp::service::{NotificationContext, RequestContext};
use rmcp::{ClientHandler, ErrorData, RoleClient};
use slimllm_core::mcp_config::McpServerEntry;
use tokio::sync::mpsc::UnboundedSender;

use crate::PROTOCOL_VERSION;
use crate::client::requests::{ClientHooks, ElicitAnswer, ServerRequest, file_uri, parse_form};
use crate::client::sampling::answer_sampling;

/// Things the front end may show.
#[derive(Clone, Debug)]
pub enum McpEvent {
    /// A tool reports how far it is. Calls run one at a time, so this belongs to the
    /// running call of `server`.
    Progress {
        server: String,
        progress: f64,
        total: Option<f64>,
        message: Option<String>,
    },
    /// A server's tools, resources or prompts were re-read after it said they changed.
    ListsChanged { server: String },
    /// A server stopped or failed (its status says why).
    ServerStatus { server: String },
}

/// Sent to the manager when a server announces a changed list.
pub(crate) type RefreshSender = UnboundedSender<String>;

#[derive(Clone)]
pub(crate) struct Handler {
    pub server: String,
    pub events: UnboundedSender<McpEvent>,
    pub refresh: RefreshSender,
    /// `<logs>/mcp-<name>.log`; MCP log messages are appended there.
    pub log_path: PathBuf,
    pub entry: Arc<McpServerEntry>,
    pub hooks: ClientHooks,
}

impl Handler {
    fn changed(&self) {
        let _ = self.refresh.send(self.server.clone());
    }
}

impl ClientHandler for Handler {
    fn get_info(&self) -> ClientConfig {
        // Offer only what this server is allowed (and what someone can answer).
        let mut capabilities = ClientCapabilities::default();
        if !self.entry.roots.is_empty() {
            capabilities.roots = Some(RootsCapabilities::default());
        }
        if self.entry.sampling && self.hooks.requests.is_some() {
            capabilities.sampling = Some(SamplingCapability::default());
        }
        if self.entry.elicitation && self.hooks.requests.is_some() {
            capabilities.elicitation = Some(ElicitationCapability::default());
        }
        ClientConfig::new(
            capabilities,
            Implementation::new("slimllm", env!("CARGO_PKG_VERSION")),
        )
        .with_protocol_version(PROTOCOL_VERSION)
    }

    async fn list_roots(
        &self,
        _context: RequestContext<RoleClient>,
    ) -> Result<ListRootsResult, ErrorData> {
        let roots = self
            .entry
            .roots
            .iter()
            .map(|path| {
                let mut root = Root::new(file_uri(path));
                root.name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                root
            })
            .collect();
        Ok(ListRootsResult::new(roots))
    }

    async fn create_message(
        &self,
        params: CreateMessageRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<CreateMessageResult, ErrorData> {
        if !self.entry.sampling {
            return Err(ErrorData::invalid_request(
                "sampling is off for this server in SlimLLM's config",
                None,
            ));
        }
        answer_sampling(&self.server, &self.hooks, params).await
    }

    async fn create_elicitation(
        &self,
        request: ElicitRequestParams,
        _context: RequestContext<RoleClient>,
    ) -> Result<ElicitResult, ErrorData> {
        let decline = Ok(ElicitResult::new(ElicitationAction::Decline));
        let (true, Some(requests)) = (self.entry.elicitation, &self.hooks.requests) else {
            return decline;
        };
        // URL elicitation would mean opening a web page; SlimLLM declines it.
        let ElicitRequestParams::FormElicitationParams {
            message,
            requested_schema,
            ..
        } = request
        else {
            return decline;
        };
        let schema = serde_json::to_value(&requested_schema).unwrap_or_default();
        let (respond, answer) = tokio::sync::oneshot::channel();
        let form = parse_form(message, &schema);
        let sent = requests.send(ServerRequest::Elicitation {
            server: self.server.clone(),
            form,
            respond,
        });
        if sent.is_err() {
            return decline;
        }
        Ok(match answer.await {
            Ok(ElicitAnswer::Accept(values)) => ElicitResult::new(ElicitationAction::Accept)
                .with_content(serde_json::Value::Object(values)),
            Ok(ElicitAnswer::Decline) => ElicitResult::new(ElicitationAction::Decline),
            Ok(ElicitAnswer::Cancel) | Err(_) => ElicitResult::new(ElicitationAction::Cancel),
        })
    }

    async fn on_progress(
        &self,
        params: ProgressNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        let _ = self.events.send(McpEvent::Progress {
            server: self.server.clone(),
            progress: params.progress,
            total: params.total,
            message: params.message,
        });
    }

    async fn on_tool_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.changed();
    }

    async fn on_resource_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.changed();
    }

    async fn on_prompt_list_changed(&self, _context: NotificationContext<RoleClient>) {
        self.changed();
    }

    async fn on_logging_message(
        &self,
        params: LoggingMessageNotificationParam,
        _context: NotificationContext<RoleClient>,
    ) {
        // Server log text is untrusted: it only goes to the file, never into the chat.
        let line = format!("[mcp log {:?}] {}\n", params.level, params.data);
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.log_path)
        {
            let _ = file.write_all(line.as_bytes());
        }
    }
}
