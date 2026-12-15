//! MCP work for the window (task 8.7): starting the `[[mcp]]` servers without blocking the
//! window, forwarding their events, and answering through the tool loop.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use rmcp::model::{ContentBlock, JsonObject, ResourceContents};
use slimllm_core::chat::ChatClient;
use slimllm_core::client::ClientSettings;
use slimllm_core::mcp_config::McpServerEntry;
use slimllm_mcp::client::{ClientHooks, McpEvent, McpManager, ServerRequest};
use slimllm_mcp::toolloop::{Approval, Approver, PendingCall, ToolLoop};
use slimllm_mcp::web::WebTools;
use tokio::sync::{mpsc, oneshot};

use crate::attach::Attachment;
use crate::backend::{Backend, ReplySender};
use crate::state::{GuiState, Outgoing, Reply, Role};

/// What the window needs to run MCP tools (from the config, like the TUI's options).
#[derive(Clone, Debug)]
pub struct McpSetup {
    pub entries: Vec<McpServerEntry>,
    pub logs_dir: PathBuf,
    pub max_tool_rounds: usize,
}

impl Backend {
    /// Starts the servers in the background; the manager arrives later (see `poll`).
    /// Sampling and elicitation requests are shown in the window (task 8.9); sampling is
    /// answered by the engine the chat uses.
    pub fn start_mcp(&mut self, state: &mut GuiState, setup: &McpSetup) {
        state.tools.configured = !setup.entries.is_empty();
        self.max_tool_rounds = setup.max_tool_rounds;
        if setup.entries.is_empty() {
            return;
        }
        let (ready_tx, ready_rx) = mpsc::unbounded_channel();
        self.mcp_ready = Some(ready_rx);
        let (entries, logs_dir) = (setup.entries.clone(), setup.logs_dir.clone());
        let (requests_tx, mut requests) = mpsc::unbounded_channel::<ServerRequest>();
        let forward = self.tx.clone();
        self.rt.spawn(async move {
            while let Some(request) = requests.recv().await {
                if !forward.send(0, Reply::ServerRequest(request)) {
                    break;
                }
            }
        });
        let hooks = ClientHooks {
            requests: Some(requests_tx),
            chat: Some(state.settings.clone()),
        };
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let (manager, events) = McpManager::start(&entries, logs_dir, hooks).await;
            tx.send(0, Reply::Mcp(manager.servers().await));
            forward_events(manager.clone(), events, tx.clone());
            let _ = ready_tx.send(manager);
            // Wake the window so it picks the manager up.
            tx.wake();
        });
    }

    /// Takes the manager once it has started.
    pub(crate) fn poll_mcp(&mut self) {
        if let Some(ready) = self.mcp_ready.as_mut()
            && let Ok(manager) = ready.try_recv()
        {
            self.manager = Some(manager);
            self.mcp_ready = None;
        }
    }

    /// Waits until the servers have started (tests).
    #[cfg(test)]
    pub async fn wait_mcp(&mut self) {
        if let Some(mut ready) = self.mcp_ready.take() {
            self.manager = ready.recv().await;
        }
    }

    pub(crate) fn fetch_mcp(&self) {
        if let Some(manager) = &self.manager {
            let (manager, tx) = (manager.clone(), self.tx.clone());
            self.rt.spawn(async move {
                tx.send(0, Reply::Mcp(manager.servers().await));
            });
        }
    }

    /// Stops the MCP servers (window closed). Blocks until they are down.
    pub fn shutdown_mcp(&mut self) {
        if let Some(manager) = self.manager.take() {
            self.rt.block_on(manager.shutdown());
        }
    }

    /// Stops the MCP servers from async code (tests).
    #[cfg(test)]
    pub async fn shutdown_mcp_async(&mut self) {
        if let Some(manager) = self.manager.take() {
            manager.shutdown().await;
        }
    }
}

/// Progress goes to the running tool block; anything else refreshes the server list.
fn forward_events(
    manager: McpManager,
    mut events: mpsc::UnboundedReceiver<McpEvent>,
    tx: ReplySender,
) {
    tokio::spawn(async move {
        while let Some(event) = events.recv().await {
            let reply = match event {
                McpEvent::Progress {
                    progress,
                    total,
                    message,
                    ..
                } => Reply::Progress {
                    progress,
                    total,
                    message,
                },
                McpEvent::ListsChanged { .. } | McpEvent::ServerStatus { .. } => {
                    Reply::Mcp(manager.servers().await)
                }
            };
            if !tx.send(0, reply) {
                break;
            }
        }
    });
}

/// Asks the window and waits for the user's answer; a closed window means "deny".
struct ChannelApprover {
    id: u64,
    tx: ReplySender,
}

impl Approver for ChannelApprover {
    async fn approve(&mut self, call: &PendingCall) -> Approval {
        let (respond, answer) = oneshot::channel();
        if !self.tx.send(self.id, Reply::Approve(call.clone(), respond)) {
            return Approval::Deny;
        }
        answer.await.unwrap_or(Approval::Deny)
    }
}

/// One question through the tool loop. Runs as its own task; aborting it cancels the HTTP
/// request and any running tool call.
pub(crate) async fn answer_with_tools(
    client: Arc<ChatClient>,
    manager: Option<McpManager>,
    web: Option<Arc<WebTools>>,
    settings: ClientSettings,
    outgoing: Outgoing,
    tx: ReplySender,
    max_tool_rounds: usize,
) {
    let id = outgoing.id;
    let send = |reply| {
        tx.send(id, reply);
    };
    let mut request = outgoing.request;
    match crate::backend::model_ops::select_chat_model(
        &settings,
        &mut request,
        outgoing.keep_model_selection,
    )
    .await
    {
        Ok(Some(model)) => send(Reply::ModelChosen(model)),
        Ok(None) => {}
        Err(error) => return send(Reply::Failed(error.to_string())),
    }
    // Internet or pictures without MCP servers: the loop still needs a manager, an empty one.
    let manager = match manager {
        Some(manager) => manager,
        None => {
            McpManager::start(&[], PathBuf::new(), Default::default())
                .await
                .0
        }
    };
    let enabled: HashSet<String> = manager
        .tools()
        .await
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !outgoing.disabled_tools.contains(name))
        .collect();
    let tool_loop = ToolLoop {
        window: None,
        client: &client,
        manager: &manager,
        max_tool_rounds,
        enabled: Some(&enabled),
        web: web.as_deref(),
        computer: None,
        picture: outgoing.picture,
    };
    let mut approvals = outgoing.approvals;
    let mut approver = ChannelApprover { id, tx: tx.clone() };
    let events_tx = tx.clone();
    let mut events = move |event| {
        events_tx.send(id, Reply::Loop(event));
    };
    match tool_loop
        .run(request, &mut approvals, &mut approver, &mut events)
        .await
    {
        Ok(outcome) => send(Reply::LoopDone(outcome, approvals)),
        Err(error) => send(Reply::Failed(error.to_string())),
    }
}

impl Backend {
    /// Reads a resource for attaching. Binary contents are refused.
    pub(crate) fn read_resource(&self, state: &mut GuiState, server: String, uri: String) {
        let Some(manager) = self.manager.clone() else {
            return state.push(Role::Info, "MCP servers are not ready yet.");
        };
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let result = async {
                let read = manager
                    .read_resource(&server, &uri)
                    .await
                    .map_err(|e| e.to_string())?;
                let mut text = String::new();
                for contents in read.contents {
                    match contents {
                        ResourceContents::TextResourceContents { text: part, .. } => {
                            text.push_str(&part);
                        }
                        _ => return Err(format!("{uri} is binary; only text can be attached")),
                    }
                }
                Ok(Attachment { server, uri, text })
            }
            .await;
            tx.send(0, Reply::Resource(result));
        });
    }

    /// Gets a prompt's messages (text only; other content becomes a short note).
    pub(crate) fn get_prompt(
        &self,
        state: &mut GuiState,
        server: String,
        name: String,
        arguments: Vec<(String, String)>,
    ) {
        let Some(manager) = self.manager.clone() else {
            return state.push(Role::Info, "MCP servers are not ready yet.");
        };
        let tx = self.tx.clone();
        self.rt.spawn(async move {
            let result = async {
                let given: JsonObject = arguments
                    .into_iter()
                    .filter(|(_, v)| !v.is_empty())
                    .map(|(k, v)| (k, serde_json::Value::String(v)))
                    .collect();
                let prompt = manager
                    .get_prompt(&server, &name, (!given.is_empty()).then_some(given))
                    .await
                    .map_err(|e| e.to_string())?;
                Ok(prompt
                    .messages
                    .into_iter()
                    .map(|m| {
                        let role = match m.role {
                            rmcp::model::Role::User => Role::User,
                            rmcp::model::Role::Assistant => Role::Assistant,
                        };
                        let text = match m.content {
                            ContentBlock::Text(text) => text.text,
                            _ => "[non-text prompt content not shown]".to_owned(),
                        };
                        (role, text)
                    })
                    .collect())
            }
            .await;
            tx.send(0, Reply::Prompt(result));
        });
    }
}
