//! TUI state and key handling. No terminal or network code here, so it is unit-testable.

use std::cell::{Cell, RefCell};
use std::collections::{HashSet, VecDeque};

use crossterm::event::{KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use slimllm_core::chat::{ChatRequest, StreamEvent, ToolCall, WireMessage};
use slimllm_core::chats::{Chat, now};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::ModelEntry;
use slimllm_core::presets::PresetFile;
use slimllm_mcp::client::ServerView;
use slimllm_mcp::toolloop::{Approval, ChatApprovals, LoopEvent, LoopOutcome, PendingCall, Window};
use tokio::sync::oneshot;

pub use crate::attach::{AttachPicker, Attachment, PickKind};
use crate::attach::{DEFAULT_MAX_RESOURCE_KIB, attachment_block};
pub use crate::chatlist::{ChatListScreen, ChatsAction};
use crate::context::{ContextUse, Counted};
use crate::input::{Areas, ChatSelection, Drag};
use crate::keys::{self, Command, Context};
pub use crate::picker::Picker;
pub use crate::presetscreen::PresetScreen;
use crate::server_requests::ServerRequests;
pub use crate::tools_ui::{ApprovalPrompt, ToolBlock, ToolsState};

#[path = "app_keys.rs"]
mod app_keys;

const WELCOME: &str = "Type / for commands. Type a message and press Enter. While answering, \
                       Enter adds your message and continues. Esc cancels an answer, clears \
                       the message box, then quits. Drag to select; Ctrl-A selects the whole \
                       message. PageUp/PageDown or the wheel scroll. Ctrl-O picks the model; \
                       Ctrl-L lists saved chats.";

/// Who wrote a line in the chat area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    /// Messages from SlimLLM itself (errors, hints); never sent to the model.
    Info,
    /// A tool call and its result (`tool` field).
    Tool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatLine {
    pub role: Role,
    pub text: String,
    /// When the line was written (RFC 3339 UTC); saved with the chat.
    pub time: String,
    /// Tool calls an assistant turn made (sent back to the model with the results).
    pub tool_calls: Vec<ToolCall>,
    /// For `Role::Tool` lines.
    pub tool: Option<ToolBlock>,
}

impl ChatLine {
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            time: now(),
            tool_calls: Vec::new(),
            tool: None,
        }
    }
}

/// A request for the event loop to send. `id` tags its replies so late events from a
/// cancelled request are ignored.
#[derive(Debug)]
pub struct Outgoing {
    pub id: u64,
    pub request: ChatRequest,
    /// This chat's "always" approvals and switched-off tools, for the tool loop.
    pub approvals: ChatApprovals,
    pub disabled_tools: HashSet<String>,
    /// The model's context, once measured: the tool loop stays inside it.
    pub window: Option<Window>,
}

/// What the event loop must do after a key.
#[derive(Debug)]
pub enum Action {
    None,
    Quit,
    Send(Outgoing),
    /// Add a user message to the active answer and continue with the updated conversation.
    Interject(String),
    /// Stop the running request (drop its HTTP connection).
    Cancel,
    /// Put this text on the clipboard.
    Copy(String),
    /// Type the clipboard's text into the message box.
    Paste,
    /// Fetch the model list from the router (`GET /models`).
    FetchModels,
    /// Saved-chat work for the event loop (it owns the store).
    Chats(ChatsAction),
    /// Write `presets` to `chat_presets.json`.
    SavePresets,
    /// `/context`: report how full the context is (`Reply::Notice`).
    ShowContext,
    /// `/cd`: change the full-access working folder.
    ChangeDir(String),
    /// `/compact`: have the model summarize the conversation (`Reply::Compacted`).
    Compact {
        id: u64,
        request: ChatRequest,
    },
    /// Refresh the MCP server list (`Reply::Mcp`).
    FetchMcp,
    /// Read an MCP resource (`Reply::Resource`).
    ReadResource {
        server: String,
        uri: String,
    },
    /// Get an MCP prompt with its arguments (`Reply::Prompt`).
    GetPrompt {
        server: String,
        name: String,
        arguments: Vec<(String, String)>,
    },
}

/// What a request task reports back.
#[derive(Debug)]
pub enum Reply {
    /// No model was chosen, so the task picked this one.
    ModelChosen(String),
    /// A message from SlimLLM itself (not tied to a request).
    Notice(String),
    /// The conversation's length (`true`: also write it in the chat, for `/context`).
    Context(std::result::Result<ContextUse, String>, bool),
    /// The summary for `/compact`.
    Compacted(std::result::Result<String, String>),
    /// The active answer accepted a user message; `merged` means no answer text existed yet.
    Interjected {
        text: String,
        merged: bool,
    },
    Event(StreamEvent),
    Failed(String),
    /// Result of a model list fetch (picker contents and loading status); not tied to a
    /// request id.
    Models(std::result::Result<Vec<ModelEntry>, String>),
    /// Tool loop progress of the running request.
    Loop(LoopEvent),
    LoopDone(LoopOutcome, ChatApprovals),
    /// The tool loop asks whether a call may run.
    Approve(PendingCall, oneshot::Sender<Approval>),
    /// MCP server states (not tied to a request).
    Mcp(Vec<ServerView>),
    /// A resource to attach, or why not (not tied to a request).
    Resource(std::result::Result<Attachment, String>),
    /// A prompt's messages (not tied to a request).
    Prompt(std::result::Result<Vec<(Role, String)>, String>),
    /// Sampling or elicitation from an MCP server (not tied to a request).
    ServerRequest(slimllm_mcp::client::ServerRequest),
    /// Progress of the running tool call (not tied to a request).
    Progress {
        progress: f64,
        total: Option<f64>,
        message: Option<String>,
    },
}

/// Chat area size from the last draw, for paging and for clamping the scroll position.
#[derive(Clone, Copy, Debug, Default)]
pub struct ChatView {
    pub height: usize,
    pub max_scroll: usize,
}

pub struct App {
    pub settings: ClientSettings,
    pub lines: Vec<ChatLine>,
    /// Input text and the cursor position in characters (not bytes).
    pub input: String,
    pub cursor: usize,
    /// Rows scrolled up from the bottom of the chat area (0 = follow the newest text).
    pub scroll_back: usize,
    /// Generation speed of the last answer, when the server reported it.
    pub tokens_per_sec: Option<f64>,
    /// Id of the request being answered.
    pub streaming: Option<u64>,
    /// Router status of the chosen model (`loading`, `loaded`, ...), from `GET /models`.
    pub model_status: Option<String>,
    /// Open model picker, drawn over the chat.
    pub picker: Option<Picker>,
    /// Open chat list (Ctrl-L), drawn over the chat.
    pub chat_list: Option<ChatListScreen>,
    /// The current chat's saved fields; its messages are built from `lines` when saving.
    pub chat: Chat,
    /// The chat changed and should be saved.
    pub dirty: bool,
    /// Sampler presets and system prompts (`chat_presets.json`).
    pub presets: PresetFile,
    /// Open presets screen (Ctrl-P), drawn over the chat.
    pub preset_screen: Option<PresetScreen>,
    /// Open key help (`?` or F1) and its scroll position.
    pub help: Option<usize>,
    /// MCP servers, tool switches, approvals (task 6.8).
    pub tools: ToolsState,
    /// Open resource or prompt picker (Ctrl-R / Ctrl-G).
    pub pick: Option<AttachPicker>,
    /// Resources attached to the next message.
    pub attachments: Vec<Attachment>,
    /// `[client] max_resource_kib`.
    pub max_resource_kib: u64,
    /// Sampling and elicitation requests from MCP servers.
    pub server_requests: ServerRequests,
    /// Context length shown in the status bar, once measured.
    pub context: Option<ContextUse>,
    /// The engine's own token count for one chat and model: preferred over counting the
    /// chat's text.
    pub(crate) counted: Option<Counted>,
    /// The full chat from before a compaction, waiting to be saved.
    pub(crate) old_chat: Option<Chat>,
    /// Messages go through the tool loop, which compacts the context itself.
    pub tool_loop: bool,
    /// Selected row of the `/` command drop-down.
    pub slash_selected: usize,
    /// Where the input selection started; it runs from here to the cursor.
    pub anchor: Option<usize>,
    /// Chat text selected with the mouse, and (set by the last draw) that text.
    pub chat_selection: Option<ChatSelection>,
    pub(crate) copied_chat: RefCell<Option<String>>,
    pub(crate) drag: Option<Drag>,
    /// Message typed while the context was nearly full: sent after it is compacted.
    pub(crate) pending: Option<String>,
    /// Messages sent during a live answer, waiting for the worker to confirm their position.
    pub(crate) pending_interjections: VecDeque<String>,
    /// A message typed while the previous request was finishing or compacting.
    pub(crate) after_reply: VecDeque<String>,
    /// First line belonging to the active turn; MCP loop results rebuild from this point.
    pub(crate) active_turn_start: Option<usize>,
    pub(crate) next_id: u64,
    pub view: Cell<ChatView>,
    pub areas: Cell<Areas>,
}

impl App {
    pub fn new(settings: ClientSettings) -> Self {
        Self {
            settings,
            lines: vec![ChatLine::new(Role::Info, WELCOME)],
            input: String::new(),
            cursor: 0,
            scroll_back: 0,
            tokens_per_sec: None,
            streaming: None,
            model_status: None,
            picker: None,
            chat_list: None,
            chat: Chat::new(),
            dirty: false,
            presets: PresetFile::default(),
            preset_screen: None,
            help: None,
            tools: ToolsState::default(),
            pick: None,
            attachments: Vec::new(),
            max_resource_kib: DEFAULT_MAX_RESOURCE_KIB,
            server_requests: ServerRequests::default(),
            context: None,
            counted: None,
            old_chat: None,
            tool_loop: false,
            slash_selected: 0,
            anchor: None,
            chat_selection: None,
            copied_chat: RefCell::new(None),
            drag: None,
            pending: None,
            pending_interjections: VecDeque::new(),
            after_reply: VecDeque::new(),
            active_turn_start: None,
            next_id: 0,
            view: Cell::new(ChatView::default()),
            areas: Cell::new(Areas::default()),
        }
    }

    pub fn push(&mut self, role: Role, text: impl Into<String>) {
        self.lines.push(ChatLine::new(role, text));
        self.scroll_back = 0;
    }

    /// The event loop accepted the current input for the running answer.
    pub(crate) fn interjection_queued(&mut self, text: String) {
        self.clear_sent_input();
        self.pending_interjections.push_back(text);
    }

    /// Keep a message for the next request when the running task has already finished.
    pub(crate) fn defer_interjection(&mut self, text: String) {
        self.clear_sent_input();
        self.after_reply.push_back(text);
    }

    fn clear_sent_input(&mut self) {
        self.input.clear();
        self.cursor = 0;
        self.anchor = None;
        self.chat_selection = None;
    }

    /// The conversation as the model sees it: the chat's system prompt, then user and
    /// answer lines, never info lines.
    pub fn history(&self) -> Vec<WireMessage> {
        let system = self
            .chat
            .system_prompt
            .as_deref()
            .filter(|p| !p.trim().is_empty())
            .map(|p| WireMessage::new("system", p));
        let turns = self.lines.iter().filter_map(|line| match line.role {
            Role::User => Some(WireMessage::new("user", &line.text)),
            Role::Assistant if !line.text.is_empty() || !line.tool_calls.is_empty() => {
                let mut message = WireMessage::new("assistant", &line.text);
                message.tool_calls = line.tool_calls.clone();
                Some(message)
            }
            Role::Tool => line.tool.as_ref().map(|block| {
                let mut message =
                    WireMessage::new("tool", block.result.clone().unwrap_or_default());
                message.tool_call_id = Some(block.call_id.clone());
                message
            }),
            _ => None,
        });
        system.into_iter().chain(turns).collect()
    }

    /// Sampler settings of the chat's preset; none (server defaults) if it was deleted.
    pub fn preset_params(&self) -> serde_json::Map<String, serde_json::Value> {
        self.chat
            .preset
            .as_deref()
            .and_then(|name| self.presets.preset(name))
            .map(slimllm_core::presets::Preset::params)
            .unwrap_or_default()
    }

    pub(crate) fn input_len(&self) -> usize {
        self.input.chars().count()
    }

    fn byte_index(&self) -> usize {
        self.input
            .char_indices()
            .nth(self.cursor)
            .map_or(self.input.len(), |(i, _)| i)
    }
}

#[cfg(test)]
#[path = "app_tests.rs"]
mod tests;
