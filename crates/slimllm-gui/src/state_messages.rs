//! What the window asks the backend to do, and what comes back.

use super::*;

/// A request for the backend to send. `id` tags its replies so late events from a
/// cancelled request are ignored.
#[derive(Debug)]
pub struct Outgoing {
    pub(crate) keep_model_selection: bool,
    pub id: u64,
    pub request: ChatRequest,
    /// This chat's "always" approvals, for the tool loop.
    pub approvals: ChatApprovals,
    /// The last answer is sent as a prefix and the reply is appended to it (Resume). Runs
    /// without the tool loop, which would rewrite the turn.
    pub continue_last: bool,
    /// The internet tools are offered and run without asking.
    pub internet: bool,
    /// Sent from the Assistant tab with its button lit: files and commands without asking, starting in this folder.
    pub assistant: Option<std::path::PathBuf>,
    /// The Assistant tab's character may be moved: the app's data folder.
    pub avatar: Option<std::path::PathBuf>,
    /// Images is set up, so the picture tool is offered.
    pub picture: bool,
    /// How full the model's context was, so a long task can summarize before it overflows.
    pub context: Option<crate::context::ContextUse>,
}

/// Draw this: the chat model is asked to turn the message `request` into a picture prompt.
#[derive(Debug)]
pub struct DrawThis {
    pub id: u64,
    pub keep_model_selection: bool,
    pub model: Option<String>,
    pub request: String,
    /// The end of the conversation up to that message, which tells what is meant.
    pub conversation: String,
    pub approvals: ChatApprovals,
}

/// Background work the state asks for.
#[derive(Debug)]
pub enum Action {
    Send(Outgoing),
    /// Yes on a picture proposal: a new picture conversation with this prompt, sent.
    DrawPicture(String),
    /// The Draw this button: write a prompt and show the proposal card (`Reply::LoopDone`).
    DrawThis(DrawThis),
    /// Fetch the model list from the router (`GET /models`).
    FetchModels,
    /// About > Check for updates.
    CheckForUpdates,
    /// Update and restart was pressed.
    InstallUpdate(slimllm_core::updates::Offer),
    /// Ask for a models folder (native dialog), save it and restart the engine.
    PickModelsFolder,
    /// Rescan the current models folder: restart the engine so `presets.ini` is rebuilt
    /// without models that were moved or deleted, then read the list again.
    RefreshModels,
    /// Try again to start the engine after a failure (`Reply::Engine`). No model is loaded.
    RetryEngine,
    /// First-run setup: check, download the engine and a starter model, or stop (`Reply::Setup`).
    Setup(crate::setup_ui::SetupAction),
    /// Model hub operations (`Reply::Hub`).
    Hub(crate::hub_state::HubAction),
    /// Open the full-access CLI with this model (`Reply::CliOpened`).
    OpenCli(Option<String>, Option<std::path::PathBuf>),
    /// Ask which file .MD points to (`Reply::AgentsFile`).
    PickAgentsFile,
    /// Tools > Release all models (`Reply::Released`).
    ReleaseAll {
        force: bool,
    },
    /// Ask the router to load or unload a model (`Reply::ModelOp`, then a fresh list).
    LoadModel(String),
    UnloadModel(String),
    /// Saved-chat work (the backend owns the store).
    Chats(ChatsAction),
    /// Choose chat files (native dialog) and import them (`Reply::ImportPicked`).
    ImportChats,
    /// Show the folder of the Assistant tab's characters in the file manager.
    ShowAvatarsFolder,
    /// Opens the closet of the character that is shown.
    ShowClosetFolder,
    /// Write `presets` (the personalities) to `chat_presets.json`.
    SavePresets,
    /// Have the model summarize the chat (`Reply::Compacted`).
    Compact {
        id: u64,
        request: ChatRequest,
    },
    /// Stop the running request (drop its HTTP connection).
    Cancel,
    /// Image actions are plain state requests until their backend is wired.
    Image(crate::image_state::ImageAction),
    #[cfg(feature = "audio")]
    /// Audio model and GPU lease work, performed in the background.
    Audio(crate::audio_state::AudioAction),
    #[cfg(feature = "audio")]
    /// Import text for the current unsaved Audio book.
    AudioBook(crate::audio_book::BookAction),
}

/// What a background task reports back, tagged with its request id (0 = not tied to a
/// request).
#[derive(Debug)]
pub enum Reply {
    /// No model was chosen, so the task picked this one.
    ModelChosen(String),
    Event(StreamEvent),
    Failed(String),
    /// Result of a load or unload request (not tied to a request).
    ModelOp {
        load: bool,
        model: String,
        result: std::result::Result<(), String>,
    },
    /// Result of changing the models folder: a message (`None` if cancelled), or why it failed.
    ModelsFolder(std::result::Result<Option<String>, String>),
    /// What the app found or did while keeping the engine up (not tied to a request).
    Engine(EngineEvent),
    /// First-run setup reports (not tied to a request; handled by the backend).
    Setup(crate::setup_ui::SetupReply),
    /// Model hub entries, download progress and Hugging Face state.
    Hub(crate::hub_state::HubReply),
    /// The chat's token count and the context size.
    Context(std::result::Result<crate::context::ContextUse, String>),
    /// The summary Compact asked for.
    Compacted(std::result::Result<String, String>),
    CliOpened(std::result::Result<String, String>),
    Released(crate::Released),
    /// The file picked for .MD (`None`: cancelled).
    AgentsFile(Option<std::path::PathBuf>),
    /// Chats read from the files the user picked, and a note for each file that failed
    /// (both empty when the dialog was cancelled).
    ImportPicked {
        chats: Vec<slimllm_core::chats::Chat>,
        problems: Vec<String>,
    },
    /// Result of a model list fetch (not tied to a request).
    Models(std::result::Result<Vec<ModelEntry>, String>),
    /// Tool loop progress of the running request.
    Loop(LoopEvent),
    LoopDone(LoopOutcome, ChatApprovals),
    /// The tool loop asks whether a call may run.
    Approve(PendingCall, oneshot::Sender<Approval>),
    /// MCP server states (not tied to a request).
    Mcp(Vec<ServerView>),
    /// Sampling or elicitation from an MCP server (not tied to a request).
    ServerRequest(slimllm_mcp::client::ServerRequest),
    /// Progress of the running tool call (not tied to a request).
    Progress {
        progress: f64,
        total: Option<f64>,
        message: Option<String>,
    },
    /// Images progress, lists and results (not tied to a request).
    Image(crate::image_backend::ImageReply),
    /// Is the chat model answering, and its request counters (for the idle unload).
    ChatActivity(bool, String),
    /// A newer version: offered, downloading, done.
    Update(crate::update_ui::UpdateReply),
    #[cfg(feature = "audio")]
    Audio(crate::audio_state::AudioReply),
    #[cfg(feature = "audio")]
    AudioBook(crate::audio_book::BookReply),
}
