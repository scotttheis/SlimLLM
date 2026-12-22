//! `McpManager`: starts the `[[mcp]]` servers, keeps their tools, resources and prompts,
//! restarts a crashed stdio server once, and shuts everything down (task 6.6). One broken
//! server shows an error and never blocks the others or the chat.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rmcp::model::{
    CallToolRequestParams, CallToolResult, ContentBlock, GetPromptRequestParams, GetPromptResult,
    JsonObject, Prompt, ReadResourceRequestParams, ReadResourceResult, Resource, ResourceTemplate,
    Tool,
};
use rmcp::service::{RunningService, RunningServiceCancellationToken, ServiceError};
use rmcp::{Peer, RoleClient};
use slimllm_core::mcp_config::{McpServerEntry, McpTransport};
use tokio::sync::{RwLock, mpsc};
use tokio::task::JoinHandle;

use crate::client::handler::{Handler, McpEvent};
use crate::client::requests::ClientHooks;
use crate::client::transport::{set_log_level, start_service};

#[path = "manager_connect.rs"]
mod connect;

/// Separates server and tool in the names the model sees: `<server>__<tool>`.
pub const NAME_SEPARATOR: &str = "__";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerStatus {
    Disabled,
    /// Not started yet: it starts when the model or the person first asks for it.
    Idle,
    Starting,
    Ready,
    Failed(String),
}

/// A copy of one server's state for the front end.
#[derive(Clone, Debug)]
pub struct ServerView {
    pub name: String,
    pub status: ServerStatus,
    /// The MCP revision in use; `None` while the server is not ready.
    pub revision: Option<String>,
    /// Tools after `tools_allow` / `tools_deny`.
    pub tools: Vec<Tool>,
    pub resources: Vec<Resource>,
    pub templates: Vec<ResourceTemplate>,
    pub prompts: Vec<Prompt>,
    pub restarts: u32,
}

#[derive(Debug, thiserror::Error)]
pub enum CallError {
    #[error("no MCP tool named '{0}'")]
    UnknownTool(String),
    #[error("MCP server '{0}' is not ready: {1}")]
    NotReady(String, String),
    #[error("the tool did not answer within {0} s")]
    Timeout(u64),
    #[error("the tool call failed: {0}")]
    Failed(String),
    /// A resource read or prompt request the server refused or that broke off.
    #[error("{0}")]
    Request(String),
}

/// Most `input_required` rounds a resource read or prompt request may take.
const MRTR_ROUNDS: usize = 8;

type Service = RunningService<RoleClient, Handler>;

struct Slot {
    entry: McpServerEntry,
    state: RwLock<SlotState>,
    /// Set when SlimLLM stops the server itself: its end is then no crash.
    stopped: AtomicBool,
    /// Held while a lazy server starts, so two askers start it once.
    starting: tokio::sync::Mutex<()>,
}

struct SlotState {
    view: ServerView,
    /// The connection; kept whole (not only its `Peer`) so `input_required` rounds can
    /// be answered through our `Handler`.
    service: Option<Arc<Service>>,
    stop: Option<RunningServiceCancellationToken>,
    watcher: Option<JoinHandle<()>>,
    /// The task reading a modern server's list-change subscription.
    listener: Option<JoinHandle<()>>,
}

struct Inner {
    slots: Vec<Arc<Slot>>,
    logs_dir: PathBuf,
    hooks: ClientHooks,
    events: mpsc::UnboundedSender<McpEvent>,
    refresh: mpsc::UnboundedSender<String>,
    shutting_down: AtomicBool,
    /// Servers start when first asked for, not all at once.
    lazy: bool,
}

#[derive(Clone)]
pub struct McpManager {
    inner: Arc<Inner>,
}

impl McpManager {
    /// Starts every enabled server at once and waits until each is ready or failed.
    /// Events (progress, changed lists, failures) arrive on the returned receiver.
    pub async fn start(
        entries: &[McpServerEntry],
        logs_dir: PathBuf,
        hooks: ClientHooks,
    ) -> (Self, mpsc::UnboundedReceiver<McpEvent>) {
        Self::begin(entries, logs_dir, hooks, false).await
    }

    /// Like [`Self::start`], but no server runs until [`Self::ensure_started`] asks for it.
    pub async fn start_lazy(
        entries: &[McpServerEntry],
        logs_dir: PathBuf,
        hooks: ClientHooks,
    ) -> (Self, mpsc::UnboundedReceiver<McpEvent>) {
        Self::begin(entries, logs_dir, hooks, true).await
    }

    async fn begin(
        entries: &[McpServerEntry],
        logs_dir: PathBuf,
        hooks: ClientHooks,
        lazy: bool,
    ) -> (Self, mpsc::UnboundedReceiver<McpEvent>) {
        let (events, events_rx) = mpsc::unbounded_channel();
        let (refresh, mut refresh_rx) = mpsc::unbounded_channel::<String>();
        let slots = entries
            .iter()
            .map(|entry| {
                let status = if entry.enabled && lazy {
                    ServerStatus::Idle
                } else if entry.enabled {
                    ServerStatus::Starting
                } else {
                    ServerStatus::Disabled
                };
                Arc::new(Slot {
                    entry: entry.clone(),
                    state: RwLock::new(SlotState {
                        view: ServerView {
                            name: entry.name.clone(),
                            status,
                            revision: None,
                            tools: Vec::new(),
                            resources: Vec::new(),
                            templates: Vec::new(),
                            prompts: Vec::new(),
                            restarts: 0,
                        },
                        service: None,
                        stop: None,
                        watcher: None,
                        listener: None,
                    }),
                    stopped: AtomicBool::new(false),
                    starting: Default::default(),
                })
            })
            .collect();
        let manager = Self {
            inner: Arc::new(Inner {
                slots,
                logs_dir,
                hooks,
                events,
                refresh,
                shutting_down: AtomicBool::new(false),
                lazy,
            }),
        };
        let starts = manager
            .inner
            .slots
            .iter()
            .filter(|slot| slot.entry.enabled && !lazy)
            .map(|slot| manager.connect(slot.clone()));
        futures_util::future::join_all(starts).await;
        // Re-read a server's lists when it says they changed.
        let weak = Arc::downgrade(&manager.inner);
        tokio::spawn(async move {
            while let Some(name) = refresh_rx.recv().await {
                let Some(inner) = weak.upgrade() else { break };
                let manager = McpManager { inner };
                if let Some(slot) = manager.slot(&name) {
                    manager.refresh_lists(&slot).await;
                    let _ = manager
                        .inner
                        .events
                        .send(McpEvent::ListsChanged { server: name });
                }
            }
        });
        (manager, events_rx)
    }

    /// True when servers start only when asked for.
    #[must_use]
    pub fn is_lazy(&self) -> bool {
        self.inner.lazy
    }

    /// Names of the enabled servers, in config order.
    #[must_use]
    pub fn app_names(&self) -> Vec<String> {
        self.inner
            .slots
            .iter()
            .filter(|s| s.entry.enabled)
            .map(|s| s.entry.name.clone())
            .collect()
    }

    /// Starts `server` if it has not been started, and says why when it cannot be used.
    pub async fn ensure_started(&self, server: &str) -> Result<(), String> {
        let slot = self
            .slot(server)
            .ok_or_else(|| format!("there is no app named '{server}'"))?;
        {
            let _starting = slot.starting.lock().await;
            if slot.state.read().await.view.status == ServerStatus::Idle {
                slot.state.write().await.view.status = ServerStatus::Starting;
                // Its own task: a cancelled answer must not leave the server half started.
                let (manager, started) = (self.clone(), slot.clone());
                let started_name = server.to_owned();
                let _ = tokio::spawn(async move {
                    manager.connect(started).await;
                    let _ = manager.inner.events.send(McpEvent::ServerStatus {
                        server: started_name,
                    });
                })
                .await;
            }
        }
        self.service(server)
            .await
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    /// Starts every server not started yet (the person asked to see what they offer).
    pub async fn start_all(&self) {
        let names = self.app_names();
        let starts = names.iter().map(|name| self.ensure_started(name));
        futures_util::future::join_all(starts).await;
    }

    fn slot(&self, name: &str) -> Option<Arc<Slot>> {
        self.inner
            .slots
            .iter()
            .find(|s| s.entry.name == name)
            .cloned()
    }

    /// Every server's state, in config order.
    pub async fn servers(&self) -> Vec<ServerView> {
        let mut views = Vec::new();
        for slot in &self.inner.slots {
            views.push(slot.state.read().await.view.clone());
        }
        views
    }

    /// Ready tools as `(<server>__<tool>, tool)`, the names the model sees.
    pub async fn tools(&self) -> Vec<(String, Tool)> {
        let mut tools = Vec::new();
        for slot in &self.inner.slots {
            let state = slot.state.read().await;
            if state.view.status == ServerStatus::Ready {
                for tool in &state.view.tools {
                    tools.push((
                        format!("{}{NAME_SEPARATOR}{}", slot.entry.name, tool.name),
                        tool.clone(),
                    ));
                }
            }
        }
        tools
    }

    /// The `[[mcp]]` entry and tool name behind a namespaced name.
    #[must_use]
    pub fn resolve(&self, qualified: &str) -> Option<(&McpServerEntry, String)> {
        let (server, tool) = qualified.split_once(NAME_SEPARATOR)?;
        let slot = self.inner.slots.iter().find(|s| s.entry.name == server)?;
        Some((&slot.entry, tool.to_owned()))
    }

    /// Calls a tool by its namespaced name with the server's `timeout_secs`. Dropping the
    /// returned future cancels the call (rmcp sends `notifications/cancelled`).
    pub async fn call_tool(
        &self,
        qualified: &str,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, CallError> {
        let (entry, tool) = self
            .resolve(qualified)
            .ok_or_else(|| CallError::UnknownTool(qualified.to_owned()))?;
        if !entry.tool_enabled(&tool) {
            return Err(CallError::UnknownTool(qualified.to_owned()));
        }
        let service = self.service(&entry.name).await?;
        // Only tools the server listed (after allow/deny) may be called; a name the model
        // made up never reaches the server.
        let listed = match self.slot(&entry.name) {
            Some(slot) => slot
                .state
                .read()
                .await
                .view
                .tools
                .iter()
                .any(|t| t.name == tool),
            None => false,
        };
        if !listed {
            return Err(CallError::UnknownTool(qualified.to_owned()));
        }
        let mut params = CallToolRequestParams::new(tool);
        if let Some(arguments) = arguments {
            params = params.with_arguments(arguments);
        }
        let limit = entry.timeout_secs;
        // `call_tool` on the service answers `input_required` rounds (2026-07-28) through
        // the `Handler`, with the same prompts and switches as a legacy server's requests.
        match tokio::time::timeout(Duration::from_secs(limit), service.call_tool(params)).await {
            Err(_) => Err(CallError::Timeout(limit)),
            Ok(Err(ServiceError::InputRequiredRoundsExceeded { max_rounds })) => {
                Ok(CallToolResult::error(vec![ContentBlock::text(format!(
                    "the server kept asking for more input ({max_rounds} rounds) and never answered"
                ))]))
            }
            Ok(Err(error)) => Err(CallError::Failed(error.to_string())),
            Ok(Ok(result)) => Ok(result),
        }
    }

    /// Reads a resource of a ready server, answering up to 8 `input_required` rounds.
    pub async fn read_resource(
        &self,
        server: &str,
        uri: &str,
    ) -> Result<ReadResourceResult, CallError> {
        let service = self.service(server).await?;
        service
            .read_resource_with_mrtr_max_rounds(ReadResourceRequestParams::new(uri), MRTR_ROUNDS)
            .await
            .map_err(|e| CallError::Request(e.to_string()))
    }

    /// Gets a prompt of a ready server, answering up to 8 `input_required` rounds.
    pub async fn get_prompt(
        &self,
        server: &str,
        name: &str,
        arguments: Option<JsonObject>,
    ) -> Result<GetPromptResult, CallError> {
        let service = self.service(server).await?;
        let mut params = GetPromptRequestParams::new(name);
        if let Some(arguments) = arguments {
            params = params.with_arguments(arguments);
        }
        service
            .get_prompt_with_mrtr_max_rounds(params, MRTR_ROUNDS)
            .await
            .map_err(|e| CallError::Request(e.to_string()))
    }

    /// A ready server's connection, for resources and prompts.
    pub async fn peer(&self, server: &str) -> Result<Peer<RoleClient>, CallError> {
        Ok(self.service(server).await?.peer().clone())
    }

    async fn service(&self, server: &str) -> Result<Arc<Service>, CallError> {
        let slot = self
            .slot(server)
            .ok_or_else(|| CallError::UnknownTool(server.to_owned()))?;
        let state = slot.state.read().await;
        match (&state.view.status, &state.service) {
            (ServerStatus::Ready, Some(service)) => Ok(service.clone()),
            (ServerStatus::Failed(why), _) => {
                Err(CallError::NotReady(server.to_owned(), why.clone()))
            }
            (status, _) => Err(CallError::NotReady(
                server.to_owned(),
                format!("{status:?}"),
            )),
        }
    }

    /// Stops every server; stdio children are closed, then killed if they do not exit.
    pub async fn shutdown(&self) {
        self.inner.shutting_down.store(true, Ordering::SeqCst);
        let mut watchers = Vec::new();
        for slot in &self.inner.slots {
            slot.stopped.store(true, Ordering::SeqCst);
            let mut state = slot.state.write().await;
            if let Some(stop) = state.stop.take() {
                stop.cancel();
            }
            state.service = None;
            if let Some(listener) = state.listener.take() {
                listener.abort();
            }
            watchers.extend(state.watcher.take());
        }
        for watcher in watchers {
            let _ = tokio::time::timeout(Duration::from_secs(10), watcher).await;
        }
    }
}
