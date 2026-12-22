//! Background work for MCP in the TUI (task 6.8): starting the `[[mcp]]` servers without
//! blocking the screen, forwarding their events, and answering with the tool loop.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

use slimllm_core::chat::{ChatClient, auto_model};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_core::mcp_config::McpServerEntry;
use slimllm_mcp::client::{ClientHooks, McpEvent, McpManager};
use slimllm_mcp::toolloop::{Approval, Approver, PendingCall, ToolLoop};
use tokio::sync::{mpsc, oneshot};

use rmcp::model::{ContentBlock, JsonObject, ResourceContents};

use crate::app::{Attachment, Outgoing, Reply, Role};
use crate::full_access::FullAccess;

pub type ReplySender = mpsc::UnboundedSender<(u64, Reply)>;

/// What the TUI needs to run MCP tools.
pub struct McpOptions {
    pub entries: Vec<McpServerEntry>,
    pub logs_dir: PathBuf,
    pub max_tool_rounds: usize,
    /// Largest resource that may be attached, in KiB.
    pub max_resource_kib: u64,
    /// The full-access CLI: files and commands without asking.
    pub full_access: Option<FullAccess>,
}

/// Starts the servers in the background; the manager arrives on the returned channel.
/// Sampling and elicitation requests are shown on screen; sampling is answered by the engine
/// the chat uses (`settings`).
pub fn start(
    options: &McpOptions,
    settings: ClientSettings,
    tx: ReplySender,
) -> mpsc::UnboundedReceiver<McpManager> {
    let (ready_tx, ready_rx) = mpsc::unbounded_channel();
    if options.entries.is_empty() {
        return ready_rx;
    }
    let (entries, logs_dir) = (options.entries.clone(), options.logs_dir.clone());
    let (requests_tx, mut requests) = mpsc::unbounded_channel();
    let forward = tx.clone();
    tokio::spawn(async move {
        while let Some(request) = requests.recv().await {
            if forward.send((0, Reply::ServerRequest(request))).is_err() {
                break;
            }
        }
    });
    let hooks = ClientHooks {
        requests: Some(requests_tx),
        chat: Some(settings),
    };
    tokio::spawn(async move {
        let (manager, events) = McpManager::start_lazy(&entries, logs_dir, hooks).await;
        let _ = tx.send((0, Reply::Mcp(manager.servers().await)));
        forward_events(manager.clone(), events, tx);
        let _ = ready_tx.send(manager);
    });
    ready_rx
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
            if tx.send((0, reply)).is_err() {
                break;
            }
        }
    });
}

/// The server list for the screen. Asking to see the tools starts the apps.
pub fn fetch_servers(manager: &McpManager, tx: &ReplySender) {
    let (manager, tx) = (manager.clone(), tx.clone());
    tokio::spawn(async move {
        manager.start_all().await;
        let _ = tx.send((0, Reply::Mcp(manager.servers().await)));
    });
}

/// Asks the screen and waits for the user's answer; a closed screen means "deny".
struct ChannelApprover {
    id: u64,
    tx: ReplySender,
    /// Full access: never ask.
    allow_all: bool,
}

impl Approver for ChannelApprover {
    async fn approve(&mut self, call: &PendingCall) -> Approval {
        if self.allow_all {
            return Approval::Once;
        }
        let (respond, answer) = oneshot::channel();
        if self
            .tx
            .send((self.id, Reply::Approve(call.clone(), respond)))
            .is_err()
        {
            return Approval::Deny;
        }
        answer.await.unwrap_or(Approval::Deny)
    }
}

/// One question through the tool loop. Runs as its own task; aborting it cancels the HTTP
/// request and any running tool call.
#[allow(clippy::too_many_arguments)] // one caller; each value is separate state
pub async fn answer_with_tools(
    (client, router): (Arc<ChatClient>, Arc<RouterClient>),
    manager: McpManager,
    settings: ClientSettings,
    outgoing: Outgoing,
    tx: ReplySender,
    max_tool_rounds: usize,
    full_access: Option<FullAccess>,
    mut interjections: mpsc::UnboundedReceiver<String>,
) {
    let id = outgoing.id;
    let send = |reply| {
        let _ = tx.send((id, reply));
    };
    let mut request = outgoing.request;
    if let Some(full) = &full_access {
        full.prepend(&mut request.messages);
    }
    if request.model.is_none() {
        match auto_model(&settings).await {
            Ok(model) => {
                send(Reply::ModelChosen(model.clone()));
                request.model = Some(model);
            }
            Err(error) => return send(Reply::Failed(error.to_string())),
        }
    }
    let enabled: HashSet<String> = manager
        .tools()
        .await
        .into_iter()
        .map(|(name, _)| name)
        .filter(|name| !outgoing.disabled_tools.contains(name))
        .collect();
    let tool_loop = ToolLoop {
        window: outgoing.window,
        client: &client,
        manager: &manager,
        max_tool_rounds,
        enabled: Some(&enabled),
        web: None,
        computer: full_access.as_ref().map(|full| &full.tools),
        picture: false,
        disabled: Some(&outgoing.disabled_tools),
    };
    let mut approvals = outgoing.approvals;
    let mut approver = ChannelApprover {
        id,
        tx: tx.clone(),
        allow_all: full_access.is_some(),
    };
    let events_tx = tx.clone();
    let mut events = move |event| {
        let _ = events_tx.send((id, Reply::Loop(event)));
    };
    match tool_loop
        .run_measuring_with_interjections(
            Some(&router),
            request,
            &mut approvals,
            &mut approver,
            &mut events,
            &mut interjections,
        )
        .await
    {
        Ok(outcome) => send(Reply::LoopDone(outcome, approvals)),
        Err(error) => {
            interjections.close();
            send(Reply::Failed(error.to_string()));
        }
    }
}

/// Reads a resource for attaching. Binary contents are refused.
pub fn read_resource(manager: &McpManager, server: String, uri: String, tx: &ReplySender) {
    let (manager, tx) = (manager.clone(), tx.clone());
    tokio::spawn(async move {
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
        let _ = tx.send((0, Reply::Resource(result)));
    });
}

/// Gets a prompt's messages (text only; other content becomes a short note).
pub fn get_prompt(
    manager: &McpManager,
    server: String,
    name: String,
    arguments: Vec<(String, String)>,
    tx: &ReplySender,
) {
    let (manager, tx) = (manager.clone(), tx.clone());
    tokio::spawn(async move {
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
        let _ = tx.send((0, Reply::Prompt(result)));
    });
}
