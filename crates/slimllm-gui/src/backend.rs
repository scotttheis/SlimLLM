//! Background work for the window: each request runs as a tokio task on the app's runtime
//! and reports back through a channel; every report wakes the window so it redraws.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use slimllm_core::Result;
use slimllm_core::chat::ChatClient;
use slimllm_core::chats::ChatStore;
use slimllm_core::client::ClientSettings;
use slimllm_core::engine::RouterClient;
use slimllm_mcp::client::McpManager;
use slimllm_mcp::web::WebTools;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use crate::chats::ChatsAction;
use crate::state::{Action, GuiState, Outgoing, Reply, Role};

/// How often the model status is re-read while a model loads.
const STATUS_POLL: Duration = Duration::from_secs(1);

#[path = "backend_update.rs"]
pub(crate) mod update;

#[path = "backend_lifecycle.rs"]
mod lifecycle;

/// Called after every reply so the window redraws (egui's `request_repaint`; a no-op in
/// tests).
pub type Wake = Arc<dyn Fn() + Send + Sync>;

/// Sends replies to the window and wakes it.
#[derive(Clone)]
pub struct ReplySender {
    tx: mpsc::UnboundedSender<(u64, Reply)>,
    wake: Wake,
}

impl ReplySender {
    /// False once the window is gone.
    pub fn send(&self, id: u64, reply: Reply) -> bool {
        let sent = self.tx.send((id, reply)).is_ok();
        (self.wake)();
        sent
    }

    /// The window is gone (nothing receives replies any more).
    pub fn is_closed(&self) -> bool {
        self.tx.is_closed()
    }

    /// Redraws the window without a reply.
    pub fn wake(&self) {
        (self.wake)();
    }
}

pub struct Backend {
    pub(crate) rt: Handle,
    pub(crate) tx: ReplySender,
    rx: mpsc::UnboundedReceiver<(u64, Reply)>,
    pub(crate) client: Arc<ChatClient>,
    pub(crate) router: Arc<RouterClient>,
    /// The running answer; aborting it drops the HTTP connection.
    task: Option<JoinHandle<()>>,
    /// The running model list fetch, and when the last one started.
    models_task: Option<JoinHandle<()>>,
    models_at: Option<Instant>,
    activity_at: Option<Instant>,
    /// Saved chats; small local files, so store work runs on the window's thread.
    store: Box<dyn ChatStore>,
    /// `chat_presets.json`; written only when the user edits personalities.
    pub presets_path: Option<PathBuf>,
    /// Saves a new models folder and restarts the engine (see `GuiOptions`).
    pub models_folder_hook: Option<crate::ModelsFolderHook>,
    pub load_mode_hook: Option<crate::LoadModeHook>,
    /// Starts the engine when the app opens and when it stops.
    pub engine: keeper::Keeper,
    pub open_cli_hook: Option<crate::OpenCliHook>,
    /// Where the folder dialog starts.
    pub models_folder: Option<PathBuf>,
    /// MCP servers once started (task 8.7); `mcp_ready` delivers them.
    pub(crate) manager: Option<McpManager>,
    pub(crate) mcp_ready: Option<mpsc::UnboundedReceiver<McpManager>>,
    pub(crate) max_tool_rounds: usize,
    /// The internet tools, made the first time the Internet button is used.
    pub(super) web: Option<Arc<WebTools>>,
    /// The Tavily key the tools were made with, so a new or removed key takes effect on the
    /// next message.
    web_key: Option<String>,
    /// `tavily_key.txt` in the data folder.
    pub search_key_file: Option<PathBuf>,
    /// SearXNG server tried first by the Internet search.
    pub searxng_url: Option<String>,
    /// Internet search does not use Exa and Firecrawl.
    pub free_search_off: bool,
    pub(crate) image_backend: Option<crate::image_backend::ImageBackend>,
    #[cfg(feature = "audio")]
    audio_backend: Option<crate::audio_backend::AudioBackend>,
    pub(crate) setup: crate::backend_setup::SetupWork,
    pub(crate) hub: hub_ops::HubWork,
    pub(crate) updates: update::UpdateWork,
}

impl Backend {
    pub fn new(
        rt: Handle,
        settings: &ClientSettings,
        wake: Wake,
        store: Box<dyn ChatStore>,
    ) -> Result<Self> {
        let (tx, rx) = mpsc::unbounded_channel();
        Ok(Self {
            rt,
            tx: ReplySender { tx, wake },
            rx,
            client: Arc::new(ChatClient::new(settings)?),
            router: Arc::new(RouterClient::new(
                settings.base_url.clone(),
                settings.api_key.clone(),
            )?),
            task: None,
            models_task: None,
            models_at: None,
            activity_at: None,
            store,
            presets_path: None,
            models_folder_hook: None,
            load_mode_hook: None,
            engine: keeper::Keeper::default(),
            open_cli_hook: None,
            models_folder: None,
            manager: None,
            mcp_ready: None,
            max_tool_rounds: slimllm_mcp::toolloop::DEFAULT_MAX_TOOL_ROUNDS,
            web: None,
            web_key: None,
            search_key_file: None,
            searxng_url: None,
            free_search_off: false,
            image_backend: None,
            #[cfg(feature = "audio")]
            audio_backend: None,
            setup: Default::default(),
            hub: Default::default(),
            updates: Default::default(),
        })
    }

    pub fn set_image_backend(
        &mut self,
        image: crate::image_backend::ImageBackend,
        state: &mut GuiState,
    ) {
        image.initialize(state);
        self.image_backend = Some(image);
    }

    #[cfg(feature = "audio")]
    pub fn set_audio_backend(
        &mut self,
        audio: crate::audio_backend::AudioBackend,
        state: &mut GuiState,
    ) {
        audio.initialize(state);
        self.audio_backend = Some(audio);
    }

    pub fn perform(&mut self, state: &mut GuiState, action: Action) {
        match action {
            Action::Send(outgoing) => self.send_chat(state, outgoing),
            Action::DrawPicture(prompt) => self.draw_picture(state, prompt),
            Action::DrawThis(ask) => self.draw_this(state, ask),
            Action::FetchModels => self.fetch_models(state),
            Action::CheckForUpdates => self.check_for_update_now(),
            Action::InstallUpdate(offer) => self.install_update(offer),
            Action::PickModelsFolder => self.pick_models_folder(),
            Action::RefreshModels => self.refresh_models(state),
            Action::SetLoadMode(mode, model) => self.set_load_mode(mode, model),
            Action::ImportChats => self.pick_import_files(state),
            Action::RetryEngine => self.retry_engine(state),
            Action::Setup(action) => self.setup_action(state, action),
            Action::Hub(action) => self.hub_action(state, action),
            Action::OpenCli(model, agents) => self.open_cli(model, agents),
            Action::PickAgentsFile => self.pick_agents_file(state),
            Action::LoadModel(model) => self.load_model(state, model),
            Action::UnloadModel(model) => self.model_op(false, model),
            Action::Chats(action) => self.chats_action(state, action),
            Action::ShowAvatarsFolder => state.avatar.show_folder(),
            Action::SavePresets => {
                let result = match &self.presets_path {
                    Some(path) => state.presets.save(path).map_err(|e| e.to_string()),
                    None => Err("no personalities file is set".to_owned()),
                };
                if let Err(error) = result {
                    state.presets_error(format!("Could not save personalities: {error}"));
                }
            }
            Action::Compact { id, request } => self.compact(state, id, request),
            Action::Cancel => {
                // Aborting drops the HTTP response, which closes the connection;
                // llama-server then stops generating.
                if let Some(task) = self.task.take() {
                    task.abort();
                }
                state.cancel();
            }
            Action::Image(action) => {
                if let Some(image) = self.image_backend.as_mut() {
                    image.perform(state, action);
                } else {
                    state.image.error = Some("Pictures are not available.".into());
                }
            }
            #[cfg(feature = "audio")]
            Action::Audio(action) => {
                if let Some(audio) = self.audio_backend.as_mut() {
                    audio.perform(state, action);
                } else {
                    state.audio.error = Some("Audio is not available in this build.".into());
                }
            }
            #[cfg(feature = "audio")]
            Action::AudioBook(action) => {
                if let Some(reason) = crate::audio_guard::replace_book_blocked(&state.audio) {
                    state.audio.book.finish_import(Err(reason.into()));
                } else if state.audio.enabled {
                    crate::audio_import::perform(&self.rt, self.tx.clone(), action);
                } else {
                    state
                        .audio
                        .book
                        .finish_import(Err("Audio is not available in this build.".into()));
                }
            }
        }
    }

    /// Saves the current chat when it changed; a failure is shown in the chat, never fatal.
    /// Called after every frame and on close.
    pub fn save(&mut self, state: &mut GuiState) {
        self.save_imports(state);
        let Some(mut chat) = state.take_save() else {
            return;
        };
        match self.store.save(&mut chat) {
            Ok(()) => {
                state.chat.updated = chat.updated;
                // A new title or a first save shows up in the side panel.
                state.on_chat_list(self.store.list().map_err(|e| e.to_string()));
            }
            Err(error) => state.push(Role::Info, format!("Could not save the chat: {error}")),
        }
    }

    /// Saves chats read by Import. An imported chat never replaces a saved one: if its id
    /// is taken it gets a new id.
    fn save_imports(&mut self, state: &mut GuiState) {
        if state.import_queue.is_empty() {
            return;
        }
        for mut chat in std::mem::take(&mut state.import_queue) {
            if self.store.load(&chat.id).is_ok() {
                chat.id = slimllm_core::chats::Chat::new().id;
            }
            if let Err(error) = self.store.import(&mut chat) {
                state.import_message = Some(format!("Could not save an imported chat: {error}"));
            }
        }
        state.on_chat_list(self.store.list().map_err(|e| e.to_string()));
    }

    /// Shows the file dialog off the window's thread, then reads the chosen files.
    fn pick_import_files(&mut self, state: &GuiState) {
        let tx = self.tx.clone();
        let start = state.export.dir.clone().unwrap_or_default();
        self.rt.spawn(async move {
            let work = tokio::task::spawn_blocking(move || {
                let mut chats = Vec::new();
                let mut problems = Vec::new();
                for path in crate::folder_dialog::pick_chat_files(&start) {
                    match read_import(&path) {
                        Ok(chat) => chats.push(chat),
                        Err(error) => problems.push(error),
                    }
                }
                (chats, problems)
            })
            .await;
            let (chats, problems) = work.unwrap_or_default();
            tx.send(0, Reply::ImportPicked { chats, problems });
        });
    }

    /// Shows the file dialog off the window's thread.
    fn pick_agents_file(&mut self, state: &GuiState) {
        let tx = self.tx.clone();
        let start = state.switches.work_dir.clone();
        self.rt.spawn_blocking(move || {
            let picked = crate::folder_dialog::pick_open_file(&start, &["md", "txt"]);
            tx.send(0, Reply::AgentsFile(picked));
        });
    }

    fn chats_action(&mut self, state: &mut GuiState, action: ChatsAction) {
        // Save first so the list and a reopened chat show the latest state.
        self.save(state);
        let result = match action {
            ChatsAction::List => Ok(()),
            ChatsAction::Open(id) => self.store.load(&id).map(|chat| state.open_chat(chat)),
            ChatsAction::Delete(id) => self.store.delete(&id),
            ChatsAction::DeleteAll(ids) => ids.iter().try_for_each(|id| self.store.delete(id)),
            ChatsAction::Rename { id, title } => self.store.load(&id).and_then(|mut chat| {
                chat.title = title;
                self.store.save(&mut chat)
            }),
        };
        let listed = result
            .and_then(|()| self.store.list())
            .map_err(|error| error.to_string());
        state.on_chat_list(listed);
    }
}

/// Sends one request and forwards its events.
async fn answer(
    client: Arc<ChatClient>,
    settings: ClientSettings,
    mut outgoing: Outgoing,
    tx: ReplySender,
) {
    let id = outgoing.id;
    let send = |reply| {
        tx.send(id, reply);
    };
    match model_ops::select_chat_model(
        &settings,
        &mut outgoing.request,
        outgoing.keep_model_selection,
    )
    .await
    {
        Ok(Some(model)) => send(Reply::ModelChosen(model)),
        Ok(None) => {}
        Err(error) => return send(Reply::Failed(error.to_string())),
    }
    let mut stream = match client.stream(&outgoing.request).await {
        Ok(stream) => stream,
        Err(error) => return send(Reply::Failed(error.to_string())),
    };
    while let Some(event) = stream.next().await {
        match event {
            Ok(event) => send(Reply::Event(event)),
            Err(error) => return send(Reply::Failed(error.to_string())),
        }
    }
}

/// Reads a file picked for import: `.txt` as a text export, anything else as a saved chat.
fn read_import(path: &std::path::Path) -> std::result::Result<slimllm_core::chats::Chat, String> {
    let is_text = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("txt"));
    if !is_text {
        return slimllm_core::chats::read_chat(path).map_err(|e| e.to_string());
    }
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read '{}': {e}", path.display()))?;
    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let mut chat = crate::export::chat_from_text(&text, &title.replace('_', " "))
        .ok_or_else(|| format!("'{}' has no text to import", path.display()))?;
    // A text file has no date inside; the file's own date stands in for it.
    if let Ok(modified) = std::fs::metadata(path).and_then(|m| m.modified()) {
        chat.updated = slimllm_core::chats::stamp_of(modified);
        chat.created.clone_from(&chat.updated);
    }
    Ok(chat)
}

#[cfg(test)]
#[path = "backend_tests.rs"]
pub(crate) mod tests;

#[path = "backend_exit.rs"]
pub(crate) mod exit;

#[path = "backend_models.rs"]
pub(crate) mod model_ops;

#[path = "backend_engine.rs"]
pub(crate) mod keeper;

#[path = "backend_web.rs"]
mod web_ops;

#[path = "backend_hub.rs"]
pub(crate) mod hub_ops;

#[path = "backend_picture.rs"]
mod picture_ops;
