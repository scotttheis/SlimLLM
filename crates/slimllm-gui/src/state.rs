//! Desktop app state. No drawing or network code here, so tests drive it directly
//! (like the TUI's `App`). Views read it and call its methods; methods that need work in
//! the background return an [`Action`] for the backend.

use slimllm_core::chat::{ChatRequest, StreamEvent, ToolCall, WireMessage};
use slimllm_core::chats::{Chat, now};
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::ModelEntry;
use slimllm_core::presets::PresetFile;
use slimllm_mcp::client::ServerView;
use slimllm_mcp::toolloop::{Approval, ChatApprovals, LoopEvent, LoopOutcome, PendingCall};
use tokio::sync::oneshot;

use crate::chats::{ChatsAction, ChatsPanel};
use crate::engine_state::{EngineEvent, EngineState};
use crate::models::ModelList;
use crate::presets::PresetWindow;
use crate::server_requests::ServerRequests;
pub use crate::tool::Tool;
use crate::tools::ToolsState;

#[path = "state_messages.rs"]
mod messages;
pub use messages::{Action, DrawThis, Outgoing, Reply};

#[path = "state_picture.rs"]
mod picture_card;
pub(crate) use picture_card::proposed_prompt;

pub const WELCOME: &str = "Type a message and press Enter (Shift+Enter for a new line). \
                           Esc or Stop cancels an answer.";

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
    /// The first feeling an answer was written with (see `avatar_feel`).
    pub feel: Option<&'static str>,
}

impl ChatLine {
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            time: now(),
            tool_calls: Vec::new(),
            tool: None,
            feel: None,
        }
    }
}

/// A tool call shown in the chat: what the model asked for and what came back.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ToolBlock {
    /// Name as the model sees it (`<server>__<tool>`).
    pub name: String,
    pub arguments: String,
    pub call_id: String,
    /// `None` while the call runs.
    pub result: Option<String>,
    pub is_error: bool,
    /// How long the call took (not saved; shown while the app runs).
    pub elapsed: Option<std::time::Duration>,
    /// Latest progress message from the server.
    pub progress: Option<String>,
}

pub struct GuiState {
    /// Current tool; switching does not discard either tool's state.
    pub tool: Tool,
    pub image: crate::image_state::ImageState,
    #[cfg(feature = "audio")]
    pub audio: crate::audio_state::AudioState,
    #[cfg(feature = "voice")]
    pub voice: crate::voice_state::VoiceGui,
    pub settings: ClientSettings,
    pub lines: Vec<ChatLine>,
    /// The input box.
    pub input: String,
    /// Id of the request being answered.
    pub streaming: Option<u64>,
    /// How the last answer ended, for the avatar's face.
    pub(crate) answer_end: slimllm_avatar::Mood,
    /// Lines before this offset were already present when the current answer started.
    pub(crate) answer_start: usize,
    pub(crate) continuing_answer: bool,
    /// Reads the feelings out of the reply (see `avatar_feel`).
    pub(crate) reply_tags: Option<crate::avatar_feel::Tags>,
    /// Generation speed of the last answer, when the server reported it.
    pub tokens_per_sec: Option<f64>,
    /// Router status of the chosen model (`loading`, `loaded`, ...).
    pub model_status: Option<String>,
    /// The router's models for the picker.
    pub model_list: ModelList,
    /// The combined Chat, Audio and Voice model hub.
    pub hub: crate::hub_state::HubState,
    /// The "Connect to Hugging Face" dialog is open.
    pub hf_dialog: bool,
    /// The app can change the models folder (it owns the engine).
    pub can_change_models_folder: bool,
    /// The engine is ours: the app may unload its models and stop it.
    pub own_engine: bool,
    /// Starting the engine, and why that failed.
    pub engine: EngineState,
    /// First-run setup: what is missing and a running download (task 18.1).
    pub setup: crate::setup_ui::SetupUi,
    /// Chat's and Audio's GPU memory for the status bar.
    pub vram: crate::vram_watch::VramWatch,
    /// The "CLI" button is offered.
    pub can_open_cli: bool,
    /// The .MD and Assistant buttons.
    pub switches: crate::chat_switches::ChatSwitches,
    /// What the last click on it did.
    pub cli_note: Option<std::result::Result<String, String>>,
    /// MCP servers, tool switches, approvals (task 8.7).
    pub tools: ToolsState,
    /// Sampling and elicitation requests from MCP servers.
    pub server_requests: ServerRequests,
    /// The current chat's saved fields; its messages are built from `lines` when saving.
    pub chat: Chat,
    /// The chat changed and should be saved.
    pub dirty: bool,
    /// This chat is never saved (`anonymous`).
    pub anonymous: bool,
    /// The message box still has to forget what was typed, for its undo.
    pub(crate) forget_typing: bool,
    /// The saved chats side panel.
    pub chats: ChatsPanel,
    /// Personalities (`chat_presets.json`).
    pub presets: PresetFile,
    /// The answer being edited in place: its line index and the text so far.
    pub editing: Option<(usize, String)>,
    /// The export box in the chats panel.
    pub export: crate::export::ExportState,
    /// Hearted models in the Chat and Audio pickers, and the folder their file is in.
    pub favorites: slimllm_core::favorites::Favorites,
    pub favorites_dir: Option<std::path::PathBuf>,
    /// Chats read from files, waiting for the backend to save them.
    pub import_queue: Vec<Chat>,
    /// Result of the last import.
    pub import_message: Option<String>,
    /// Open personality editor.
    pub preset_window: Option<PresetWindow>,
    /// The Assistant tab's character.
    pub avatar: crate::avatar_pick::AvatarPick,
    pub avatar_view: crate::avatar_state::AvatarView,
    /// The ribbon: open tab, Help window, folders it shows (task 8.12).
    pub ribbon: crate::ribbon::Ribbon,
    /// Side panels shown (View tab, task 8.12).
    pub show_chats: bool,
    pub show_side: bool,
    /// Left pane widths the user dragged to (saved in gui_settings.json).
    pub pane_widths: crate::prefs::PaneWidths,
    /// Tabs whose panes go back to their default widths at the end of this frame.
    pub pane_reset: Vec<slimllm_core::panes::PaneTab>,
    /// "Keep loaded" minutes and the idle timers.
    pub(crate) idle: crate::idle_unload::IdleUnload,
    /// Internet button: the model may search and read web pages, without asking.
    pub internet: bool,
    /// Call id of the picture proposal Change was pressed on.
    pub(crate) picture_change: Option<String>,
    /// Spell checking in the message and edit boxes (spell_ui.rs).
    pub spelling: crate::spell_ui::Spelling,
    pub(crate) next_id: u64,
    /// Context gauge and Compact (context.rs).
    pub context: crate::context::ContextGauge,
    /// The newer version on offer, if any.
    pub(crate) update: crate::update_ui::UpdateState,
}

impl GuiState {
    pub fn new(settings: ClientSettings) -> Self {
        Self {
            tool: Tool::Chat,
            image: crate::image_state::ImageState::default(),
            #[cfg(feature = "audio")]
            audio: crate::audio_state::AudioState::default(),
            #[cfg(feature = "voice")]
            voice: crate::voice_state::VoiceGui::default(),
            settings,
            lines: vec![ChatLine::new(Role::Info, WELCOME)],
            input: String::new(),
            streaming: None,
            answer_end: Default::default(),
            answer_start: 0,
            continuing_answer: false,
            reply_tags: None,
            tokens_per_sec: None,
            model_status: None,
            model_list: ModelList::default(),
            hub: crate::hub_state::HubState::default(),
            hf_dialog: false,
            can_change_models_folder: false,
            own_engine: false,
            engine: EngineState::default(),
            setup: Default::default(),
            vram: Default::default(),
            can_open_cli: false,
            cli_note: None,
            switches: Default::default(),
            tools: ToolsState::default(),
            server_requests: ServerRequests::default(),
            chat: Chat::new(),
            dirty: false,
            anonymous: false,
            forget_typing: false,
            chats: ChatsPanel::default(),
            presets: PresetFile::default(),
            editing: None,
            export: Default::default(),
            favorites: Default::default(),
            favorites_dir: None,
            import_queue: Vec::new(),
            import_message: None,
            preset_window: None,
            avatar: Default::default(),
            avatar_view: Default::default(),
            ribbon: Default::default(),
            show_chats: true,
            show_side: true,
            pane_widths: Default::default(),
            pane_reset: Vec::new(),
            idle: Default::default(),
            internet: false,
            picture_change: None,
            spelling: Default::default(),
            next_id: 0,
            context: Default::default(),
            update: Default::default(),
        }
    }

    pub fn push(&mut self, role: Role, text: impl Into<String>) {
        self.lines.push(ChatLine::new(role, text));
    }

    /// Send button or Enter: the input becomes a user line and a request. Nothing happens
    /// for an empty input or while an answer streams.
    pub fn submit(&mut self) -> Option<Action> {
        let text = self.input.trim().to_owned();
        if text.is_empty() || self.streaming.is_some() || self.context.compacting.is_some() {
            return None;
        }
        if let Some(action) = self.typed_yes(&text) {
            return Some(action);
        }
        if self.typed_no(&text) {
            return None;
        }
        if let Some(action) = self.accept_offer(&text) {
            return Some(action);
        }
        // The text stays in the box until the graphics card is released.
        if self.chat_send_blocked().is_some() {
            return None;
        }
        if self.chosen_missing().is_some() {
            // The engine lacks the model; the typed text stays for after Load.
            let note = "This model isn't downloaded yet. Press Load.";
            if self.lines.last().is_none_or(|line| line.text != note) {
                self.push(Role::Info, note);
            }
            return None;
        }
        if !self.agents_ready() {
            return None;
        }
        self.input.clear();
        self.push(Role::User, text);
        Some(self.start_request())
    }

    /// Adds an empty answer line and builds the request for the conversation so far.
    pub(crate) fn start_request(&mut self) -> Action {
        self.answer_start = self.lines.len();
        self.push(Role::Assistant, "");
        self.build_request(false)
    }

    /// Resume: the request ends with the last answer, and the reply is appended to it.
    pub(crate) fn continue_request(&mut self) -> Action {
        self.build_request(true)
    }

    fn build_request(&mut self, continue_last: bool) -> Action {
        let mut messages = self.history();
        if let Some(instructions) = self.switch_instructions() {
            crate::chat_switches::prepend(&mut messages, &instructions);
        }
        self.feels_begin();
        self.next_id += 1;
        self.streaming = Some(self.next_id);
        self.continuing_answer = continue_last;
        let mut request = ChatRequest {
            model: self.settings.model.clone(),
            messages,
            params: serde_json::Map::new(),
        };
        if continue_last {
            request.prefill_answer();
        }
        Action::Send(Outgoing {
            keep_model_selection: self.model_list.keep_selection,
            id: self.next_id,
            request,
            approvals: self.tools.approvals.clone(),
            continue_last,
            internet: self.internet && !self.anonymous,
            assistant: self.full_access().then(|| self.switches.work_dir.clone()),
            avatar: self.avatar_moves(),
            picture: self.picture_ready(),
            context: self.context.measured,
        })
    }

    /// Stop button or Esc: cancels the running answer, if any.
    pub fn stop(&mut self) -> Option<Action> {
        #[cfg(feature = "voice")]
        self.voice_stop_speaking();
        self.streaming.is_some().then_some(Action::Cancel)
    }

    /// The conversation as the model sees it: the chat's system prompt, then user, answer
    /// and tool lines, never info lines.
    pub fn history(&self) -> Vec<WireMessage> {
        let system = self.system_words().map(|p| WireMessage::new("system", p));
        let tags = self.avatar_moves().is_some();
        let turns = self.lines.iter().filter_map(|line| match line.role {
            Role::User => Some(WireMessage::new("user", &line.text)),
            Role::Assistant if !line.text.is_empty() || !line.tool_calls.is_empty() => {
                // A model that sees its answers without their tags stops writing them.
                let feel = line.feel.filter(|_| tags);
                let feel = feel.map_or_else(String::new, |feel| format!("[{feel}] "));
                let mut message = WireMessage::new("assistant", format!("{feel}{}", line.text));
                message.tool_calls = line.tool_calls.clone();
                Some(message)
            }
            Role::Tool => line.tool.as_ref().map(|block| {
                let mut message =
                    WireMessage::new("tool", block.result.clone().unwrap_or_default());
                message.tool_call_id = Some(block.call_id.clone());
                message
            }),
            // Info lines, and an answer with no text yet.
            Role::Info | Role::Assistant => None,
        });
        system.into_iter().chain(turns).collect()
    }

    /// The status bar: server, model (and whether it is loading), speed, MCP.
    pub fn status_text(&self) -> String {
        let model = self
            .settings
            .model
            .as_deref()
            .unwrap_or("(server's choice)");
        let mut parts = vec![
            format!("Server {}", self.settings.base_url),
            format!("Model {model}"),
        ];
        if self.model_status.as_deref() == Some("loading") {
            parts.push("loading model".into());
        }
        if let Some(error) = &self.model_list.op_error {
            parts.push(error.clone());
        }
        if let Some(speed) = self.tokens_per_sec {
            parts.push(format!("{speed:.1} tok/s"));
        }
        parts.push(self.tools.summary());
        parts.join("  |  ")
    }
}
