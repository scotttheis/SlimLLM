//! Audio book, narrator, generation and export tools for the MCP server.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex, RwLock};
use std::thread::JoinHandle;
use std::time::Duration;

use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{CallToolResult, ContentBlock};
use rmcp::schemars::{self, JsonSchema};
use rmcp::{tool, tool_router};
use serde::Deserialize;
use serde_json::{Value, json};
use slimllm_audio::book::{
    Book, BookSettings, LineStatus, SavedBook, SplitMode, list_books, valid_book_name,
};
use slimllm_audio::export::{ExportOutcome, ExportProgress, export_book};
use slimllm_audio::lease::{self as gpu, Clock, EngineHost, GpuProbe, TakenGpu};
use slimllm_audio::narrators::{AccentTag, GenderTag, Narrator, NarratorStore};
use slimllm_audio::play_along::PlayAlong;
use slimllm_audio::session::Session;
use slimllm_audio::traits::VoiceRef;
use slimllm_audio::words::{self, WordRule};
use slimllm_audio::worker::{GenState, Job, WorkerCmd, WorkerEvent, WorkerHandle, spawn_worker};
use slimllm_audio::{
    AudioDevice, Cancel, Device, EngineFactory, ExportFormat, ModelEntry, SpeakRequest,
};
use slimllm_core::config::Config;
use slimllm_core::paths::AppPaths;
use slimllm_sound::{AudioOut, LivePlayer, PlayEvent, PlayItem, Player};
use tokio::sync::Mutex;

use crate::server::{ServerContext, SlimServer};

const MAX_PAUSE_MS: u32 = 60_000;
static NEXT_SAY_TEMP: AtomicU64 = AtomicU64::new(0);

/// Dependencies for Audio MCP operations. Tests can supply fakes; production uses the real
/// speech engines, SlimLLM host control, NVIDIA probe and Tokio clock.
#[derive(Clone)]
pub struct AudioRuntimeOptions {
    pub factory: Arc<dyn EngineFactory>,
    pub host: Arc<dyn EngineHost>,
    pub probe: Arc<dyn GpuProbe>,
    pub clock: Arc<dyn Clock>,
    /// Opens the output device lazily, when a caller requests playback.
    pub output_factory: Arc<dyn Fn() -> Result<Arc<dyn AudioOut>, String> + Send + Sync>,
}

/// Shared Audio state for all concurrent MCP tool calls.
#[derive(Clone)]
pub(crate) struct AudioRuntime {
    options: Arc<AudioRuntimeOptions>,
    state: Arc<Mutex<AudioState>>,
    output_lock: Arc<Mutex<()>>,
    /// The model download that may be running (task 9.18).
    downloads: Arc<StdMutex<tools_models::DownloadSlot>>,
}

#[derive(Default)]
struct AudioState {
    session: Option<Arc<StdMutex<Session>>>,
    narrators: Option<Arc<RwLock<NarratorStore>>>,
    output: Option<Arc<dyn AudioOut>>,
    player: Option<Player>,
    /// The running job, so audio_play can follow it line by line.
    along: Option<PlayAlong>,
    /// Hands lines that finish later to the player; closed when the job ends.
    more: Option<std::sync::mpsc::Sender<PlayItem>>,
    live_player: Option<LivePlayer>,
    playback: PlaybackStatus,
    say_task: Option<SayTask>,
    worker: Option<WorkerHandle>,
    taken_gpu: Option<TakenGpu>,
    starting: bool,
    generation: GenerationStatus,
    export: Option<ExportTask>,
    last_export: Option<String>,
    last_gpu_message: Option<String>,
}

#[derive(Default)]
struct GenerationStatus {
    active: bool,
    state: String,
    model: Option<String>,
    device: Option<String>,
    done: usize,
    total: usize,
    failed: Vec<String>,
    error: Option<String>,
}

struct PlaybackStatus {
    active: bool,
    paused: bool,
    mode: Option<String>,
    state: String,
    current_line_id: Option<String>,
    done: usize,
    total: usize,
    error: Option<String>,
}

impl Default for PlaybackStatus {
    fn default() -> Self {
        Self {
            active: false,
            paused: false,
            mode: None,
            state: "idle".into(),
            current_line_id: None,
            done: 0,
            total: 0,
            error: None,
        }
    }
}

struct ExportTask {
    cancel: Cancel,
    output: PathBuf,
    progress: Arc<StdMutex<Option<ExportProgress>>>,
    result: Arc<StdMutex<Option<String>>>,
    thread: Option<JoinHandle<()>>,
}

struct SayTask {
    cancel: Cancel,
    progress: Arc<StdMutex<SayProgress>>,
}

struct SayProgress {
    active: bool,
    state: String,
    output: PathBuf,
    model: String,
    device: String,
    error: Option<String>,
    message: Option<String>,
}

struct SayRequest {
    text: String,
    output: PathBuf,
    voice: VoiceRef,
    speed: f32,
    style: Option<String>,
    overwrite: bool,
}

mod book;
mod control;
mod export;
mod generation;
mod narrators;
mod params;
mod playback;
mod say;
mod state;
mod tools_books;
mod tools_edit;
mod tools_generate;
mod tools_models;
mod tools_narrators;
mod tools_transport;
mod util;

pub use params::*;
use state::*;
use util::*;

impl SlimServer {
    /// Every Audio MCP tool, gathered from the per-area routers.
    #[must_use]
    pub fn audio_router() -> rmcp::handler::server::router::tool::ToolRouter<Self> {
        Self::audio_books_router()
            + Self::audio_edit_router()
            + Self::audio_narrators_router()
            + Self::audio_generate_router()
            + Self::audio_transport_router()
            + Self::audio_models_router()
    }
}

fn create_settings(
    split: Option<&str>,
    pause_line_ms: Option<u32>,
    pause_sentence_ms: Option<u32>,
) -> Result<BookSettings, String> {
    if pause_line_ms.is_some_and(|value| value > MAX_PAUSE_MS)
        || pause_sentence_ms.is_some_and(|value| value > MAX_PAUSE_MS)
    {
        return Err(format!(
            "Pauses must be between 0 and {MAX_PAUSE_MS} milliseconds."
        ));
    }
    Ok(BookSettings {
        split: parse_split(split)?,
        pause_line_ms: pause_line_ms.unwrap_or_default(),
        pause_sentence_ms: pause_sentence_ms.unwrap_or_default(),
    })
}

#[cfg(feature = "audio")]
pub fn real_options(ctx: &ServerContext) -> AudioRuntimeOptions {
    use slimllm_audio::engines::RealFactory;
    use slimllm_audio::lease::{NvidiaSmi, SlimHost, TokioClock};
    use slimllm_sound::CpalOut;

    AudioRuntimeOptions {
        factory: Arc::new(RealFactory::new_with_install_dir(
            ctx.paths.data_dir(),
            ctx.paths.install_dir(),
        )),
        host: Arc::new(SlimHost {
            config: ctx.config.clone(),
            config_path: ctx.config_path.clone(),
            paths: ctx.paths.clone(),
            exe: ctx.exe.clone(),
        }),
        probe: Arc::new(NvidiaSmi),
        clock: Arc::new(TokioClock),
        output_factory: Arc::new(|| {
            CpalOut::new("")
                .map(|output| Arc::new(output) as Arc<dyn AudioOut>)
                .map_err(|error| error.to_string())
        }),
    }
}
