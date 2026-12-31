//! MCP work for the window (task 8.7): starting the `[[mcp]]` servers without blocking the
//! window, forwarding their events, and answering through the tool loop.

use std::path::PathBuf;
use std::sync::Arc;

use slimllm_core::chat::ChatClient;
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_core::mcp_config::McpServerEntry;
use slimllm_mcp::client::{ClientHooks, McpEvent, McpManager, ServerRequest};
use slimllm_mcp::computer::ComputerTools;
use slimllm_mcp::server_avatar_tools::AvatarTools;
use slimllm_mcp::toolloop::{
    Approval, Approver, DEFAULT_MAX_TOOL_ROUNDS, PendingCall, ToolLoop, Window,
};
use slimllm_mcp::web::WebTools;
use tokio::sync::{mpsc, oneshot};

use crate::backend::{Backend, ReplySender};
use crate::state::{GuiState, Outgoing, Reply};

/// Tool rounds per message while Assistant is lit.
const ASSISTANT_TOOL_ROUNDS: usize = 100;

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
            let (manager, events) = McpManager::start_lazy(&entries, logs_dir, hooks).await;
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
    /// Assistant is lit: never ask.
    allow_all: bool,
}

impl Approver for ChannelApprover {
    async fn approve(&mut self, call: &PendingCall) -> Approval {
        if self.allow_all {
            return Approval::Once;
        }
        let (respond, answer) = oneshot::channel();
        if !self.tx.send(self.id, Reply::Approve(call.clone(), respond)) {
            return Approval::Deny;
        }
        answer.await.unwrap_or(Approval::Deny)
    }
}

/// One question through the tool loop. Runs as its own task; aborting it cancels the HTTP
/// request and any running tool call.
#[expect(
    clippy::too_many_arguments,
    reason = "one task takes all it needs by value"
)]
pub(crate) async fn answer_with_tools(
    client: Arc<ChatClient>,
    manager: Option<McpManager>,
    web: Option<Arc<WebTools>>,
    settings: ClientSettings,
    outgoing: Outgoing,
    tx: ReplySender,
    max_tool_rounds: usize,
    router: Arc<RouterClient>,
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
    let computer = outgoing.assistant.as_deref().map(ComputerTools::new);
    let avatar = outgoing
        .avatar
        .map(|dir| AvatarTools::new(dir, computer.is_some()));
    // Real work takes many rounds, unless the person set their own limit.
    let max_tool_rounds = if computer.is_some() && max_tool_rounds == DEFAULT_MAX_TOOL_ROUNDS {
        ASSISTANT_TOOL_ROUNDS
    } else {
        max_tool_rounds
    };
    let tool_loop = ToolLoop {
        // Unknown until the model is loaded; then the loop asks the engine itself.
        window: outgoing.context.map(|c| Window {
            size: c.size,
            used: Some(c.used),
        }),
        client: &client,
        manager: &manager,
        max_tool_rounds,
        enabled: None,
        web: web.as_deref(),
        computer: computer.as_ref(),
        avatar: avatar.as_ref(),
        picture: outgoing.picture,
        disabled: None,
    };
    let mut approvals = outgoing.approvals;
    let mut approver = ChannelApprover {
        id,
        tx: tx.clone(),
        allow_all: computer.is_some(),
    };
    let events_tx = tx.clone();
    let mut events = move |event| {
        events_tx.send(id, Reply::Loop(event));
    };
    match tool_loop
        .run_measuring(
            Some(router.as_ref()),
            request,
            &mut approvals,
            &mut approver,
            &mut events,
        )
        .await
    {
        Ok(outcome) => send(Reply::LoopDone(outcome, approvals)),
        Err(error) => send(Reply::Failed(error.to_string())),
    }
}
