//! Playback of generated clips arriving over a standard mpsc channel.

use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::audio_out::AudioOut;
use crate::live_worker::{self, LiveCommand};
use crate::{PlayEvent, SoundError};

#[derive(Clone, Debug, PartialEq)]
pub struct LiveClip {
    pub id: String,
    pub sample_rate: u32,
    pub samples: Vec<f32>,
}

/// Plays incoming clips in order while keeping only one local clip waiting for output.
pub struct LivePlayer {
    commands: Sender<LiveCommand>,
    events: Receiver<PlayEvent>,
    output: Arc<dyn AudioOut>,
    feed_gate: Arc<Mutex<()>>,
    generation: Arc<AtomicU64>,
    queued_ahead: Arc<AtomicUsize>,
    ended: AtomicBool,
    thread: Option<JoinHandle<()>>,
}

impl LivePlayer {
    pub fn spawn<T>(output: Arc<dyn AudioOut>, receiver: Receiver<T>, gap_ms: u32) -> Self
    where
        T: Into<LiveClip> + Send + 'static,
    {
        let (command_tx, command_rx) = mpsc::channel();
        let (event_tx, event_rx) = mpsc::channel();
        let feed_gate = Arc::new(Mutex::new(()));
        let generation = Arc::new(AtomicU64::new(0));
        let queued_ahead = Arc::new(AtomicUsize::new(0));
        let worker_output = output.clone();
        let worker_gate = feed_gate.clone();
        let worker_generation = generation.clone();
        let worker_queued = queued_ahead.clone();
        let failure_events = event_tx.clone();
        let thread = match thread::Builder::new()
            .name("slimllm-live-player".into())
            .spawn(move || {
                live_worker::run(live_worker::LiveWorker {
                    output: worker_output,
                    receiver,
                    gap_ms,
                    commands: command_rx,
                    events: event_tx,
                    feed_gate: worker_gate,
                    generation: worker_generation,
                    queued_ahead: worker_queued,
                });
            }) {
            Ok(thread) => Some(thread),
            Err(error) => {
                let _ = failure_events.send(PlayEvent::LineFailed {
                    id: "live-stream".into(),
                    error: SoundError::StreamConfig(format!(
                        "Could not start live playback: {error}"
                    ))
                    .to_string(),
                });
                let _ = failure_events.send(PlayEvent::Finished);
                None
            }
        };
        Self {
            commands: command_tx,
            events: event_rx,
            output,
            feed_gate,
            generation,
            queued_ahead,
            ended: AtomicBool::new(thread.is_none()),
            thread,
        }
    }

    pub fn events(&self) -> &Receiver<PlayEvent> {
        &self.events
    }

    /// Number of clips held by LivePlayer before their first sample is sent to output.
    pub fn queued_ahead(&self) -> usize {
        self.queued_ahead.load(Ordering::Acquire)
    }

    pub fn pause(&self) {
        if let Err(error) = self.commands.send(LiveCommand::Pause) {
            tracing::debug!(%error, "live player has already stopped");
        }
    }

    pub fn resume(&self) {
        if let Err(error) = self.commands.send(LiveCommand::Resume) {
            tracing::debug!(%error, "live player has already stopped");
        }
    }

    /// Clears queued output and drains waiting clips from the input channel.
    pub fn stop(&self) {
        if self.ended.swap(true, Ordering::AcqRel) {
            return;
        }
        self.generation.fetch_add(1, Ordering::AcqRel);
        match self.feed_gate.lock() {
            Ok(_guard) => self.output.stop(),
            Err(poisoned) => {
                let _guard = poisoned.into_inner();
                self.output.stop();
            }
        }
        let (ack_tx, ack_rx) = mpsc::channel();
        if self.commands.send(LiveCommand::Stop(ack_tx)).is_ok()
            && ack_rx.recv_timeout(Duration::from_millis(50)).is_err()
        {
            tracing::debug!("live stream stop is still draining input");
        }
    }

    pub fn shutdown(mut self) {
        self.stop();
        self.join_thread();
    }

    fn join_thread(&mut self) {
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
        {
            tracing::error!("live player thread exited unexpectedly");
        }
    }
}

impl Drop for LivePlayer {
    fn drop(&mut self) {
        self.stop();
        self.join_thread();
    }
}
