//! Desktop chat client for SlimLLM (`slimllm gui`, Phase 8), built with egui (eframe). Like
//! the TUI it is a plain API client of llama-server (the project plan 1.3.3). The state
//! ([`state::GuiState`]) has no drawing code; [`view`] draws it; [`backend`] runs requests
//! on the app's tokio runtime.

mod app_icon;
mod assistant_view;
#[cfg(feature = "audio")]
pub mod audio_backend;
#[cfg(feature = "audio")]
mod audio_book;
#[cfg(feature = "audio")]
mod audio_book_sample;
#[cfg(feature = "audio")]
mod audio_book_table;
#[cfg(feature = "audio")]
mod audio_book_table_ids;
#[cfg(feature = "audio")]
mod audio_book_table_paint;
#[cfg(feature = "audio")]
mod audio_book_view;
#[cfg(feature = "audio")]
mod audio_gen;
#[cfg(feature = "audio")]
mod audio_gen_backend;
#[cfg(feature = "audio")]
mod audio_gen_view;
#[cfg(feature = "audio")]
mod audio_guard;
#[cfg(feature = "audio")]
mod audio_help;
#[cfg(feature = "audio")]
mod audio_import;
mod audio_lease;
#[cfg(feature = "audio")]
mod audio_left;
#[cfg(feature = "audio")]
mod audio_left_export;
// Shared by Audio, Voice and Assistant: a build without one of them leaves some items unused.
mod anonymous;
#[cfg_attr(not(all(feature = "audio", feature = "voice")), allow(dead_code))]
mod audio_metal;
#[cfg(feature = "audio")]
mod audio_narr;
#[cfg(feature = "audio")]
mod audio_narr_list;
#[cfg(feature = "audio")]
mod audio_narr_source;
#[cfg(feature = "audio")]
mod audio_narr_view;
#[cfg(feature = "audio")]
mod audio_narr_view_ids;
#[cfg(feature = "audio")]
mod audio_picker;
#[cfg(feature = "audio")]
mod audio_picker_view;
#[cfg(feature = "audio")]
mod audio_ribbon;
#[cfg(feature = "audio")]
mod audio_saved_books;
#[cfg(feature = "audio")]
mod audio_saved_view;
#[cfg(feature = "audio")]
mod audio_side;
#[cfg(feature = "audio")]
mod audio_state;
#[cfg(feature = "audio")]
mod audio_view;
#[cfg(feature = "audio")]
mod audio_words;
#[cfg(feature = "audio")]
mod audio_words_view;
mod avatar_alive;
mod avatar_camera;
mod avatar_closet_panel;
mod avatar_feel;
mod avatar_gesture_panel;
mod avatar_gestures;
mod avatar_gl;
mod avatar_gl_back;
mod avatar_gl_material;
mod avatar_gl_model;
mod avatar_gl_program;
mod avatar_gl_shadow;
mod avatar_lighting;
mod avatar_menus;
mod avatar_mood;
mod avatar_personality;
mod avatar_pick;
mod avatar_shader;
mod avatar_shader_light;
mod avatar_state;
mod backend;
mod backend_mcp;
mod backend_setup;
mod background_show;
mod background_ui;
mod chat_switches;
mod chats;
mod context;
mod edit_menu;
mod edits;
mod engine_state;
mod export;
mod folder_dialog;
mod gpu_handback;
mod image_pick;
mod image_queue;
mod release_all;
pub use release_all::Released;
#[allow(dead_code)]
mod hub_state;
mod idle_unload;
pub mod image_backend;
mod image_cards;
mod image_improve;
mod image_incoming;
mod image_list;
mod image_menu;
mod image_preview;
mod image_side;
mod image_state;
#[cfg(test)]
mod image_state_tests;
mod image_upscale;
mod image_view;
mod install_location;
mod markdown;
mod model_list_rows;
mod model_rows;
mod models;
#[cfg(all(windows, feature = "audio"))]
mod native_open;
mod open_page;
mod prefs;
mod presets;
#[cfg(test)]
mod real_tests;
mod replies;
mod ribbon;
mod server_requests;
mod setup_ui;
mod shot;
mod shot_avatar;
mod shot_bmp;
mod shot_images;
mod shot_png;
mod spell_ui;
mod state;
mod view_about;
// Shared by Audio, Voice and Chat: a build without one of them leaves some items unused.
#[cfg_attr(not(all(feature = "audio", feature = "voice")), allow(dead_code))]
mod theme;
mod theme_fonts;
mod tool;
mod tool_switch;
mod tools;
mod update_ui;
mod view;
mod view_answer_actions;
mod view_chats;
mod vram_watch;
mod wheel_scroll;
// Shared by Audio, Voice and Chat: a build without one of them leaves some items unused.
#[cfg_attr(not(all(feature = "audio", feature = "voice")), allow(dead_code))]
mod view_dialog;
mod view_engine;
mod view_export;
mod view_feed;
mod view_input;
mod view_markdown;
mod view_picture;
mod view_presets;
mod view_requests;
mod view_ribbon;
mod view_setup;
mod view_side;
mod view_switches;
mod view_tools;
#[cfg(feature = "voice")]
mod view_voice;
#[cfg(feature = "voice")]
mod view_voice_models;
#[cfg(feature = "voice")]
mod voice_models;
#[cfg(feature = "voice")]
mod voice_transport;
// Shared by Audio, Voice and Chat: a build without one of them leaves some items unused.
#[cfg_attr(not(all(feature = "audio", feature = "voice")), allow(dead_code))]
mod view_widgets;
#[cfg(feature = "voice")]
pub mod voice_backend;
#[cfg(feature = "voice")]
pub mod voice_state;
mod window_link;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;
#[cfg(feature = "audio")]
use slimllm_audio::lease::{Clock, EngineHost, GpuProbe};
#[cfg(feature = "audio")]
use slimllm_audio::traits::EngineFactory;
#[cfg(feature = "audio")]
use slimllm_core::audio_config::AudioConfig;
use slimllm_core::chats::JsonChatStore;
use slimllm_core::client::ClientSettings;
use slimllm_core::mcp_config::McpServerEntry;
use slimllm_core::paths::AppPaths;
use slimllm_core::{Error, Result};

use crate::backend::Backend;
use crate::state::GuiState;

/// What the GUI needs to run MCP tools (same values as the TUI's options).
pub struct GuiOptions {
    pub entries: Vec<McpServerEntry>,
    pub logs_dir: PathBuf,
    pub max_tool_rounds: usize,
    /// Saves a new models folder and restarts the engine so it uses it; returns a short
    /// message. `None` hides the "Models folder..." button (the engine is not ours).
    pub change_models_folder: Option<ModelsFolderHook>,
    /// The engine on this PC is the app's own: it may unload its models.
    pub own_engine: bool,
    /// Starts the engine in the background (same as `slimllm start`, no model loaded). The
    /// app runs it when it opens and when the engine stops, if the server address is on
    /// this PC. `None`: the app never starts it.
    pub start_engine: Option<StartEngineHook>,
    /// Stops the engine process completely when the window closes (same as `slimllm stop`).
    /// `None`: the engine is left running.
    pub stop_engine: Option<StartEngineHook>,
    /// Opens the full-access terminal chat with the chosen model. `None` hides the "CLI"
    /// button.
    pub open_cli: Option<OpenCliHook>,
    /// Tools > Release all models. `None`: it only reports that it cannot.
    pub release_all: Option<ReleaseAllHook>,
    /// The folder the Assistant button starts in (`[client] work_dir`).
    pub work_dir: PathBuf,
    /// The models folder now in use, where the folder dialog starts.
    pub models_folder: Option<PathBuf>,
    /// Reads the config for first-run setup (task 18.1): the panel that downloads the engine
    /// and a starter model when they are missing. `None` hides it (the engine is not ours).
    pub setup: Option<SetupLoader>,
    /// The config file the app was started with; the model list saves extra folders there.
    pub config_path: Option<PathBuf>,
    /// SearXNG server the Internet search tries first (`[client] searxng_url`).
    pub searxng_url: Option<String>,
    /// `[client] free_search`: whether Exa and Firecrawl are searched.
    pub free_search: bool,
    /// Where newer versions are asked for (`[updates] feed`); empty: never.
    pub update_feed: String,
    /// Audio engine and lease services; absent when Audio is disabled in config.
    /// Images services; absent when `[images]` is off.
    pub image: Option<image_backend::ImageOptions>,
    #[cfg(feature = "audio")]
    pub audio: Option<audio_backend::AudioOptions>,
    /// Voice engines and settings; supplied by Voice-capable builds so the Chat panel can
    /// show its runtime switch even when CLI/MCP Voice is disabled in config.
    #[cfg(feature = "voice")]
    pub voice: Option<voice_backend::VoiceOptions>,
}

/// See [`GuiOptions::change_models_folder`]. Blocking: it runs on a worker thread.
pub type ModelsFolderHook =
    Arc<dyn Fn(PathBuf) -> std::result::Result<String, String> + Send + Sync>;

/// See [`GuiOptions::start_engine`]. Blocking: it runs on a worker thread.
pub type StartEngineHook = Arc<dyn Fn() -> std::result::Result<(), String> + Send + Sync>;

/// See [`GuiOptions::open_cli`]; the arguments are the chosen model and, when .MD is lit,
/// the agents file.
pub type OpenCliHook = Arc<
    dyn Fn(Option<String>, Option<PathBuf>) -> std::result::Result<String, String> + Send + Sync,
>;

/// Releases every model (Tools > Release all models); `true` breaks another program's hold.
/// Blocking: it runs on a worker thread.
pub type ReleaseAllHook = Arc<dyn Fn(bool) -> Released + Send + Sync>;

/// Services the GUI needs to load Audio models and coordinate GPU ownership.
#[cfg(feature = "audio")]
pub struct AudioOptions {
    pub config: AudioConfig,
    pub paths: AppPaths,
    pub factory: Arc<dyn EngineFactory>,
    pub host: Arc<dyn EngineHost>,
    pub probe: Arc<dyn GpuProbe>,
    pub clock: Arc<dyn Clock>,
}

pub use backend_setup::SetupLoader;

mod gui_app;
pub use gui_app::run;
pub use install_location::choose_install_location;
