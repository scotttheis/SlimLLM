//! Real generation, playback and export work for the Audio controls.
//!
//! The generation worker keeps the engine it receives. Unload and Release stop that worker
//! on a blocking task, then return the GPU lease; the engine is not moved back to the UI-owned
//! `Shared` slot.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use slimllm_audio::book::Book;
use slimllm_audio::narrators::NarratorStore;
use slimllm_audio::play_along::PlayAlong;
use slimllm_audio::session::Session;
use slimllm_audio::traits::SpeechEngine;
use slimllm_audio::worker::{
    GenState, Job, WorkerCmd, WorkerEvent, WorkerHandle, WorkerOptions, spawn_worker_with_options,
};
use slimllm_core::audio_config::ExportFormat;
use slimllm_sound::{AudioOut, LivePlayer, PlayEvent, PlayItem, Player};
use tokio::runtime::Handle;
use tokio::task::JoinHandle as TokioJoinHandle;

use crate::audio_gen::{AudioGenAction, AudioGenReply};
use crate::state::GuiState;

#[path = "audio_gen_backend_jobs.rs"]
mod jobs;

#[path = "audio_gen_backend_export.rs"]
mod export_ops;
#[path = "audio_gen_backend_playback.rs"]
mod playback;
pub(crate) use playback::real_output;

pub(crate) type OutputFactory = Arc<dyn Fn() -> Result<Arc<dyn AudioOut>, String> + Send + Sync>;
type Wake = Arc<dyn Fn() + Send + Sync>;

pub(crate) struct AudioGenBackend {
    worker: Option<WorkerHandle>,
    /// The book the worker writes into; a new book needs a new worker.
    worker_session: Option<Arc<Mutex<Session>>>,
    player: Option<Player>,
    /// The running job, so Play can follow it line by line.
    along: Option<PlayAlong>,
    /// Hands the lines that finish later to the player; closed when the job ends.
    more: Option<Sender<PlayItem>>,
    live_player: Option<LivePlayer>,
    output: Option<Arc<dyn AudioOut>>,
    output_factory: OutputFactory,
    exporter: Arc<dyn export_ops::ExportRunner>,
    ffmpeg_program: String,
    books_dir: PathBuf,
    format: ExportFormat,
    wake: Wake,
    replies: Sender<AudioGenReply>,
    incoming: Receiver<AudioGenReply>,
    playback_poll: bool,
    /// The file player reported Paused: nothing changes until the user resumes or stops, so
    /// the window stops polling it (it redrew about 33 times a second while paused).
    playback_paused: bool,
    live_poll: bool,
    /// The live job ended and its player is playing what it still holds.
    live_draining: bool,
    /// The live player reported Paused (nothing to poll for until Resume or Stop).
    live_paused: bool,
    export: Option<export_ops::ExportTask>,
    narrator_store: Arc<RwLock<NarratorStore>>,
}

impl AudioGenBackend {
    pub(crate) fn new(
        output_factory: OutputFactory,
        ffmpeg_program: String,
        books_dir: PathBuf,
        format: ExportFormat,
        wake: Wake,
    ) -> Self {
        Self::with_exporter(
            output_factory,
            ffmpeg_program,
            books_dir,
            format,
            wake,
            Arc::new(export_ops::FfmpegExporter),
        )
    }

    fn with_exporter(
        output_factory: OutputFactory,
        ffmpeg_program: String,
        books_dir: PathBuf,
        format: ExportFormat,
        wake: Wake,
        exporter: Arc<dyn export_ops::ExportRunner>,
    ) -> Self {
        let (replies, incoming) = mpsc::channel();
        Self {
            worker: None,
            worker_session: None,
            player: None,
            along: None,
            more: None,
            live_player: None,
            output: None,
            output_factory,
            exporter,
            ffmpeg_program,
            books_dir,
            format,
            wake,
            replies,
            incoming,
            playback_poll: false,
            playback_paused: false,
            live_poll: false,
            live_draining: false,
            live_paused: false,
            export: None,
            narrator_store: Arc::new(RwLock::new(NarratorStore::empty(Path::new("")))),
        }
    }

    pub(crate) fn set_narrator_store(&mut self, store: Arc<RwLock<NarratorStore>>) {
        self.narrator_store = store;
    }

    pub(crate) fn has_worker(&self) -> bool {
        self.worker.is_some()
    }

    pub(crate) fn worker_busy(&self) -> bool {
        self.worker.as_ref().is_some_and(WorkerHandle::is_busy)
    }

    pub(crate) fn default_format(&self) -> ExportFormat {
        self.format
    }

    #[cfg(test)]
    pub(crate) fn configured_ffmpeg(&self) -> &str {
        &self.ffmpeg_program
    }

    pub(crate) fn prepare(&mut self, state: &mut GuiState, action: &AudioGenAction) -> bool {
        if !matches!(action, AudioGenAction::StartLive { .. }) {
            return true;
        }
        match self.ensure_output() {
            Ok(_) => true,
            Err(error) => {
                reject_generation(state, error);
                false
            }
        }
    }

    pub(crate) fn perform(
        &mut self,
        state: &mut GuiState,
        action: AudioGenAction,
        engine: Option<Box<dyn SpeechEngine>>,
    ) {
        match action {
            AudioGenAction::Start(job) => self.start_job(state, job, engine),
            AudioGenAction::Pause => self.send_worker(state, WorkerCmd::Pause),
            AudioGenAction::Continue => self.send_worker(state, WorkerCmd::Continue),
            AudioGenAction::Stop => self.stop(state),
            AudioGenAction::Play => self.play(state),
            AudioGenAction::TogglePlayback => self.toggle_playback(state),
            AudioGenAction::StartLive { from } => self.start_live(state, from, engine),
            AudioGenAction::StopLive => self.stop_live(state),
            AudioGenAction::ChooseExport => self.choose_export(state),
            AudioGenAction::ExportTo(path) => self.export_to(state, path),
            AudioGenAction::CancelExport => self.cancel_export(),
        }
    }

    pub(crate) fn poll(&mut self) -> Vec<AudioGenReply> {
        let mut replies = Vec::new();
        let mut job_ended = false;
        if let Some(worker) = self.worker.as_ref() {
            loop {
                match worker.events().try_recv() {
                    Ok(WorkerEvent::State(GenState::Idle)) if worker.is_busy() => {}
                    Ok(event) => {
                        if let Some(along) = self.along.as_mut() {
                            along.note(&event);
                        }
                        if matches!(
                            &event,
                            WorkerEvent::State(GenState::Idle | GenState::Complete { .. })
                        ) {
                            self.live_poll = false;
                            job_ended = true;
                        }
                        replies.push(AudioGenReply::Worker(event));
                    }
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                }
            }
        }
        self.play_finished_lines(job_ended);
        // The live job is over: close its channel, so the live player plays what it still has
        // and then reports Finished instead of waiting for more lines forever (15.5).
        if job_ended
            && self.live_player.is_some()
            && let Some(worker) = self.worker.as_mut()
        {
            drop(worker.take_live_audio());
            self.live_draining = true;
        }
        if let Some(player) = self.player.as_ref() {
            while let Ok(event) = player.events().try_recv() {
                if matches!(&event, PlayEvent::Stopped | PlayEvent::Finished) {
                    self.playback_poll = false;
                }
                match &event {
                    PlayEvent::Paused => self.playback_paused = true,
                    PlayEvent::Resumed | PlayEvent::Stopped | PlayEvent::Finished => {
                        self.playback_paused = false;
                    }
                    _ => {}
                }
                replies.push(AudioGenReply::Playback(event));
            }
        }
        let mut live_done = false;
        if let Some(player) = self.live_player.as_ref() {
            while let Ok(event) = player.events().try_recv() {
                match &event {
                    PlayEvent::Stopped | PlayEvent::Finished => live_done = true,
                    PlayEvent::Paused => self.live_paused = true,
                    PlayEvent::Resumed => self.live_paused = false,
                    _ => {}
                }
                replies.push(AudioGenReply::Playback(event));
            }
        }
        // Its thread has ended, so this does not wait. Kept, a finished or paused live player
        // woke 100 times a second until the next stream (15.5).
        if live_done && let Some(player) = self.live_player.take() {
            player.shutdown();
        }
        if self.live_player.is_none() {
            self.live_draining = false;
            self.live_paused = false;
        }
        while let Ok(reply) = self.incoming.try_recv() {
            replies.push(reply);
        }
        self.reap_export();
        replies
    }

    pub(crate) fn repaint_after(&self) -> Option<Duration> {
        // After a live job, keep polling while its last lines play, so Finished is seen.
        let live_tail = self.live_draining && !self.live_paused;
        ((self.playback_poll && !self.playback_paused)
            || self.live_poll
            || live_tail
            || self.export.is_some())
        .then_some(Duration::from_millis(30))
    }

    pub(crate) fn shutdown_for_unload(&mut self, runtime: &Handle) -> Option<TokioJoinHandle<()>> {
        if let Some(player) = self.player.as_ref() {
            player.stop();
        }
        if let Some(player) = self.live_player.as_ref() {
            player.stop();
        }
        let worker = self.worker.take();
        self.worker_session = None;
        self.along = None;
        self.more = None;
        let player = self.player.take();
        let live_player = self.live_player.take();
        let output = self.output.take();
        self.playback_poll = false;
        self.live_poll = false;
        (worker.is_some() || player.is_some() || live_player.is_some() || output.is_some()).then(
            || {
                runtime.spawn_blocking(move || {
                    if let Some(worker) = worker {
                        worker.shutdown();
                    }
                    if let Some(player) = player {
                        player.shutdown();
                    }
                    if let Some(player) = live_player {
                        player.shutdown();
                    }
                    drop(output);
                })
            },
        )
    }

    pub(crate) fn shutdown(&mut self, runtime: &Handle) -> Option<TokioJoinHandle<()>> {
        self.cancel_export();
        let audio = self.shutdown_for_unload(runtime);
        let export = self.export.take();
        match (audio, export) {
            (None, None) => None,
            (Some(audio), None) => Some(audio),
            (None, Some(export)) => Some(runtime.spawn_blocking(move || {
                export_ops::join_export(export);
            })),
            (Some(audio), Some(export)) => Some(runtime.spawn(async move {
                if let Err(error) = audio.await {
                    tracing::warn!(%error, "Audio shutdown task failed");
                }
                if let Err(error) = tokio::task::spawn_blocking(move || {
                    export_ops::join_export(export);
                })
                .await
                {
                    tracing::warn!(%error, "Audio export shutdown task failed");
                }
            })),
        }
    }

    #[cfg(test)]
    pub(super) fn for_tests(output: Arc<dyn AudioOut>) -> Self {
        let factory_output = Arc::clone(&output);
        let output_factory: OutputFactory = Arc::new(move || Ok(Arc::clone(&factory_output)));
        Self::with_exporter(
            output_factory,
            String::new(),
            PathBuf::new(),
            ExportFormat::Mp3,
            Arc::new(|| {}),
            Arc::new(export_ops::FfmpegExporter),
        )
    }
}

pub(super) fn session_snapshot(state: &GuiState) -> Option<(Book, PathBuf)> {
    let session = state.audio.book.session_handle()?;
    let session = session.lock().ok()?;
    Some((session.book().clone(), session.working_dir().to_path_buf()))
}

pub(super) fn reject_generation(state: &mut GuiState, message: String) {
    state.audio.generating = false;
    state.audio.generation.live_streaming = false;
    state.audio.generation.phase = GenState::Idle;
    state.audio.book.message = Some(message);
}

#[cfg(test)]
#[path = "audio_gen_backend_tests.rs"]
mod tests;
