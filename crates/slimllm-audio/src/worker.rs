//! Background generation for Audio books. The worker owns the speech engine and only briefly
//! locks the shared session to read lines or commit results.

use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread::{self, JoinHandle};

use crate::session::Session;
use crate::traits::{Cancel, SpeechEngine, VoiceRef};

#[path = "worker_handle.rs"]
mod handle;
pub use handle::WorkerHandle;

/// Maximum number of characters passed to one engine request.
pub const MAX_CHARS: usize = 300;
/// Seconds per trimmed character outside this range need a user's check.
pub const CHECK_RANGE: (f32, f32) = (0.02, 0.5);

pub type LineId = String;

#[derive(Clone, Debug, PartialEq)]
pub enum Job {
    GenerateAll,
    GenerateSelected(Vec<LineId>),
    Regen(LineId),
    RegenerateAll,
    LiveStream { from: LineId },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkerCmd {
    Start(Job),
    Pause,
    Continue,
    Stop,
    Shutdown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum WorkerEvent {
    LineStarted(LineId),
    LineDone { id: LineId, secs: f32, check: bool },
    LineFailed { id: LineId, error: String },
    LineSkipped(LineId),
    Progress { done: usize, total: usize },
    State(GenState),
    Error(String),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GenState {
    Idle,
    Preparing,
    Processing,
    Paused,
    Complete { failed: Vec<LineId> },
}

#[derive(Clone, Debug, PartialEq)]
pub struct LiveLine {
    pub id: LineId,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

impl From<LiveLine> for slimllm_sound::LiveClip {
    fn from(line: LiveLine) -> Self {
        Self {
            id: line.id,
            sample_rate: line.sample_rate,
            samples: line.samples,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct NarratorSnapshot {
    pub name: String,
    pub voice: VoiceRef,
    pub speed: f32,
    pub pitch_semitones: f32,
    pub style: Option<String>,
}

pub trait NarratorSource: Send + Sync {
    fn snapshot(&self, name: &str) -> Option<NarratorSnapshot>;
    fn default_narrator(&self) -> Option<String>;

    /// Engine required by this narrator, when the source can provide it.
    fn required_engine(&self, _name: &str) -> Option<String> {
        None
    }
}

/// Small mutable narrator source for tests and non-GUI callers.
#[derive(Default)]
pub struct StaticNarrators {
    narrators: RwLock<HashMap<String, NarratorSnapshot>>,
    default: RwLock<Option<String>>,
}

impl StaticNarrators {
    pub fn new(
        narrators: impl IntoIterator<Item = NarratorSnapshot>,
        default: Option<String>,
    ) -> Self {
        let narrators = narrators
            .into_iter()
            .map(|narrator| (narrator.name.clone(), narrator))
            .collect();
        Self {
            narrators: RwLock::new(narrators),
            default: RwLock::new(default),
        }
    }

    pub fn insert(&self, narrator: NarratorSnapshot) -> bool {
        match self.narrators.write() {
            Ok(mut narrators) => {
                narrators.insert(narrator.name.clone(), narrator);
                true
            }
            Err(_) => {
                tracing::error!("static narrator lock is poisoned");
                false
            }
        }
    }

    pub fn set_default(&self, default: Option<String>) -> bool {
        match self.default.write() {
            Ok(mut current) => {
                *current = default;
                true
            }
            Err(_) => {
                tracing::error!("static narrator default lock is poisoned");
                false
            }
        }
    }
}

impl NarratorSource for StaticNarrators {
    fn snapshot(&self, name: &str) -> Option<NarratorSnapshot> {
        self.narrators.read().ok()?.get(name).cloned()
    }

    fn default_narrator(&self) -> Option<String> {
        self.default.read().ok()?.clone()
    }
}

pub trait PostProcess: Send + Sync {
    fn process(&self, samples: Vec<f32>, sample_rate: u32, narrator: &NarratorSnapshot)
    -> Vec<f32>;
}

#[derive(Clone, Copy, Debug, Default)]
pub struct NoPostProcess;

impl PostProcess for NoPostProcess {
    fn process(
        &self,
        samples: Vec<f32>,
        _sample_rate: u32,
        _narrator: &NarratorSnapshot,
    ) -> Vec<f32> {
        samples
    }
}

pub(crate) type WakeCallback = Arc<Mutex<Box<dyn Fn() + Send>>>;

pub struct WorkerOptions {
    pub check_range: (f32, f32),
    pub post_process: Arc<dyn PostProcess>,
    pub(crate) wake: Option<WakeCallback>,
}

impl Default for WorkerOptions {
    fn default() -> Self {
        Self {
            check_range: CHECK_RANGE,
            post_process: Arc::new(NoPostProcess),
            wake: None,
        }
    }
}

impl WorkerOptions {
    #[must_use]
    pub fn with_check_range(mut self, range: (f32, f32)) -> Self {
        self.check_range = range;
        self
    }

    pub fn with_post_process(mut self, post_process: Arc<dyn PostProcess>) -> Self {
        self.post_process = post_process;
        self
    }

    #[must_use]
    pub fn with_wake(mut self, wake: Box<dyn Fn() + Send>) -> Self {
        self.wake = Some(Arc::new(Mutex::new(wake)));
        self
    }
}

/// The worker's end of the current live channel, replaced by `take_live_audio`.
pub(crate) type LiveSender = Arc<Mutex<SyncSender<LiveLine>>>;

pub fn spawn_worker(
    engine: Box<dyn SpeechEngine>,
    session: Arc<Mutex<Session>>,
    narrators: Arc<dyn NarratorSource>,
) -> WorkerHandle {
    spawn_worker_with_options(engine, session, narrators, WorkerOptions::default())
}

pub fn spawn_worker_with_options(
    engine: Box<dyn SpeechEngine>,
    session: Arc<Mutex<Session>>,
    narrators: Arc<dyn NarratorSource>,
    options: WorkerOptions,
) -> WorkerHandle {
    let (command_sender, command_receiver) = mpsc::channel();
    let (event_sender, event_receiver) = mpsc::channel();
    let (live_sender, live_receiver) = mpsc::sync_channel(1);
    let live_sender: LiveSender = Arc::new(Mutex::new(live_sender));
    let thread_live = live_sender.clone();
    let cancel = Cancel::new();
    let busy = Arc::new(AtomicBool::new(false));
    let signal_gate = Arc::new(Mutex::new(()));
    let thread_cancel = cancel.clone();
    let thread_busy = busy.clone();
    let thread_gate = signal_gate.clone();
    let fallback_events = event_sender.clone();
    let fallback_wake = options.wake.clone();
    let spawned = thread::Builder::new()
        .name("slimllm-audio-worker".into())
        .spawn(move || {
            let worker = crate::worker_run::WorkerRuntime {
                engine,
                session,
                narrators,
                commands: command_receiver,
                events: event_sender,
                live_audio: thread_live,
                cancel: thread_cancel,
                busy: thread_busy,
                signal_gate: thread_gate,
                options,
            };
            crate::worker_run::run_worker(worker)
        });

    let thread = match spawned {
        Ok(thread) => Some(thread),
        Err(error) => {
            tracing::error!(%error, "could not start generation worker");
            send_spawn_error(&fallback_events, &fallback_wake, error.to_string());
            None
        }
    };

    WorkerHandle {
        commands: command_sender,
        events: event_receiver,
        live_audio: live_receiver,
        live_sender,
        cancel,
        busy,
        signal_gate,
        thread,
    }
}

fn send_spawn_error(events: &Sender<WorkerEvent>, wake: &Option<WakeCallback>, error: String) {
    for event in [
        WorkerEvent::Error(format!("Could not start the generation worker: {error}")),
        WorkerEvent::State(GenState::Idle),
    ] {
        let _ = events.send(event);
        invoke_wake(wake);
    }
}

pub(crate) fn invoke_wake(wake: &Option<WakeCallback>) {
    let Some(callback) = wake else {
        return;
    };
    match callback.lock() {
        Ok(callback) => {
            if catch_unwind(AssertUnwindSafe(&**callback)).is_err() {
                tracing::error!("worker wake callback panicked");
            }
        }
        Err(_) => tracing::error!("worker wake callback lock is poisoned"),
    }
}

/// Summary shown after a job finishes, using line ids as the displayed line numbers.
#[must_use]
pub fn complete_message(failed: &[LineId]) -> String {
    match failed.len() {
        0 => "All complete".into(),
        1 => format!("All complete, 1 line failed: {}", failed[0]),
        count => format!("All complete, {count} lines failed: {}", failed.join(", ")),
    }
}
