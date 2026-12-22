//! File playback controls and event types.

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use crate::SoundError;
use crate::audio_out::AudioOut;
use crate::player_worker;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayItem {
    pub id: String,
    pub path: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlayEvent {
    LineStarted(String),
    LineFinished(String),
    LineFailed { id: String, error: String },
    Paused,
    Resumed,
    Stopped,
    Finished,
}

pub(crate) enum PlayerCommand {
    Play {
        items: Vec<PlayItem>,
        /// Later items; the run ends once this closes and everything has played.
        more: Option<Receiver<PlayItem>>,
        gap_ms: u32,
        generation: u64,
    },
    Pause,
    Resume,
    Stop,
    Shutdown,
}

/// A command thread that reads WAV files and feeds short chunks to an output.
pub struct Player {
    commands: Sender<PlayerCommand>,
    events: Receiver<PlayEvent>,
    output: Arc<dyn AudioOut>,
    feed_gate: Arc<Mutex<()>>,
    generation: Arc<AtomicU64>,
    thread: Option<JoinHandle<()>>,
}

impl Player {
    pub fn new(output: Arc<dyn AudioOut>) -> Result<Self, SoundError> {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let feed_gate = Arc::new(Mutex::new(()));
        let generation = Arc::new(AtomicU64::new(0));
        let worker_output = output.clone();
        let worker_gate = feed_gate.clone();
        let worker_generation = generation.clone();
        let thread = thread::Builder::new()
            .name("slimllm-sound-player".into())
            .spawn(move || {
                player_worker::run(
                    worker_output,
                    command_rx,
                    event_tx,
                    worker_gate,
                    worker_generation,
                );
            })
            .map_err(|error| {
                SoundError::StreamConfig(format!("Could not start audio playback: {error}"))
            })?;
        Ok(Self {
            commands: command_tx,
            events: event_rx,
            output,
            feed_gate,
            generation,
            thread: Some(thread),
        })
    }

    /// Plays exactly the items supplied, in their order, with silence between successful lines.
    pub fn play(&self, items: Vec<PlayItem>, gap_ms: u32) -> Result<(), SoundError> {
        self.start(items, None, gap_ms)
    }

    /// Plays `items`, then whatever arrives on `more`, waiting quietly in between. Playback
    /// finishes when the sender is dropped and the last item has played.
    pub fn play_along(
        &self,
        items: Vec<PlayItem>,
        more: Receiver<PlayItem>,
        gap_ms: u32,
    ) -> Result<(), SoundError> {
        self.start(items, Some(more), gap_ms)
    }

    fn start(
        &self,
        items: Vec<PlayItem>,
        more: Option<Receiver<PlayItem>>,
        gap_ms: u32,
    ) -> Result<(), SoundError> {
        let generation = self
            .generation
            .fetch_add(1, Ordering::AcqRel)
            .wrapping_add(1);
        self.commands
            .send(PlayerCommand::Play {
                items,
                more,
                gap_ms,
                generation,
            })
            .map_err(|_| SoundError::StreamConfig("the audio player has stopped".into()))
    }

    pub fn pause(&self) {
        self.send_control(PlayerCommand::Pause);
    }

    pub fn resume(&self) {
        self.send_control(PlayerCommand::Resume);
    }

    /// Clears queued samples immediately, then tells the player thread to end the current run.
    pub fn stop(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.stop_output();
        self.send_control(PlayerCommand::Stop);
    }

    #[must_use]
    pub fn events(&self) -> &Receiver<PlayEvent> {
        &self.events
    }

    /// Stops playback and joins its command thread.
    pub fn shutdown(mut self) {
        self.shutdown_inner();
    }

    fn send_control(&self, command: PlayerCommand) {
        if let Err(error) = self.commands.send(command) {
            tracing::debug!(%error, "audio player has already stopped");
        }
    }

    fn stop_output(&self) {
        match self.feed_gate.lock() {
            Ok(_guard) => self.output.stop(),
            Err(poisoned) => {
                let _guard = poisoned.into_inner();
                self.output.stop();
            }
        }
    }

    fn shutdown_inner(&mut self) {
        if self.thread.is_none() {
            return;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        self.stop_output();
        self.send_control(PlayerCommand::Shutdown);
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("audio player thread exited unexpectedly");
        }
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.shutdown_inner();
    }
}
