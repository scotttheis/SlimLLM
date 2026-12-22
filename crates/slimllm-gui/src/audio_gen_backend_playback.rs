//! File playback and Live Stream output for Audio controls.

use slimllm_audio::book::LineStatus;
use slimllm_audio::worker::{Job, WorkerCmd};
use slimllm_sound::{AudioOut, CpalOut, LivePlayer, PlayItem, Player};

use crate::state::GuiState;

use super::{AudioGenBackend, reject_generation, session_snapshot};

impl AudioGenBackend {
    pub(super) fn ensure_output(&mut self) -> Result<std::sync::Arc<dyn AudioOut>, String> {
        if let Some(output) = self.output.as_ref() {
            return Ok(std::sync::Arc::clone(output));
        }
        let output = (self.output_factory)()?;
        self.output = Some(std::sync::Arc::clone(&output));
        Ok(output)
    }

    pub(super) fn start_live(
        &mut self,
        state: &mut GuiState,
        from: String,
        engine: Option<Box<dyn slimllm_audio::traits::SpeechEngine>>,
    ) {
        let Some((book, _)) = session_snapshot(state) else {
            reject_generation(state, "Open a book first".into());
            return;
        };
        if !self.ensure_worker(state, engine) {
            return;
        }
        if let Some(player) = self.player.as_ref() {
            player.stop();
        }
        let output = match self.ensure_output() {
            Ok(output) => output,
            Err(error) => {
                reject_generation(state, error);
                return;
            }
        };
        // A new player on a new channel every time: the one from a stopped stream still holds
        // the rest of its line and the next line waiting (15.5).
        let receiver = match self.worker.as_mut() {
            Some(worker) => worker.take_live_audio(),
            None => {
                reject_generation(state, "The generation worker is unavailable".into());
                return;
            }
        };
        if let Some(old) = self.live_player.take() {
            old.shutdown();
        }
        self.along = None;
        self.more = None;
        self.live_draining = false;
        self.live_paused = false;
        self.live_player = Some(LivePlayer::spawn(
            output,
            receiver,
            book.settings.pause_line_ms,
        ));
        self.playback_poll = false;
        self.live_poll = true;
        state.audio.generation.playback_active = true;
        state.audio.generation.playback_paused = false;
        state.audio.generation.transport_status = "Live stream is playing".into();
        self.send_worker(state, WorkerCmd::Start(Job::LiveStream { from }));
    }

    pub(super) fn play(&mut self, state: &mut GuiState) {
        if state.audio.generation.playback_active {
            if state.audio.generation.playback_paused {
                self.toggle_playback(state);
            }
            return;
        }
        let Some((book, book_dir)) = session_snapshot(state) else {
            state.audio.book.message = Some("Open a book first".into());
            return;
        };
        // While a job runs, Play takes the job's finished lines and keeps going as more finish.
        let following = self.worker_busy().then_some(self.along.as_mut()).flatten();
        let waiting = following.is_some();
        let ready = following.map(|along| {
            along.restart();
            along.ready(&book)
        });
        let selection = state.audio.book.selection.clone();
        let items: Vec<_> = book
            .lines
            .iter()
            .filter(|line| {
                line.status == LineStatus::Done
                    && match &ready {
                        Some(ready) => ready.contains(&line.id),
                        None => selection.is_empty() || selection.contains(&line.id),
                    }
            })
            .filter_map(|line| {
                line.audio.as_ref().map(|audio| PlayItem {
                    id: line.id.clone(),
                    path: book_dir.join(audio),
                })
            })
            .collect();
        if items.is_empty() && !waiting {
            state.audio.book.message = Some("No generated audio to play".into());
            return;
        }
        let output = match self.ensure_output() {
            Ok(output) => output,
            Err(error) => {
                state.audio.book.message = Some(error);
                return;
            }
        };
        if self.player.is_none() {
            match Player::new(output) {
                Ok(player) => self.player = Some(player),
                Err(error) => {
                    state.audio.book.message = Some(error.to_string());
                    return;
                }
            }
        }
        let Some(player) = self.player.as_ref() else {
            state.audio.book.message = Some("The audio player is unavailable".into());
            return;
        };
        let nothing_yet = items.is_empty();
        let gap_ms = book.settings.pause_line_ms;
        self.more = None;
        let started = if waiting {
            let (more, later) = std::sync::mpsc::channel();
            self.more = Some(more);
            player.play_along(items, later, gap_ms)
        } else {
            player.play(items, gap_ms)
        };
        match started {
            Ok(()) => {
                self.playback_poll = true;
                self.playback_paused = false;
                state.audio.generation.playback_active = true;
                state.audio.generation.playback_paused = false;
                state.audio.generation.transport_status = if nothing_yet {
                    "Waiting for the first line".into()
                } else {
                    "Playing audio".into()
                };
                state.audio.book.message = None;
            }
            Err(error) => state.audio.book.message = Some(error.to_string()),
        }
    }

    /// Hands lines the job has finished since to the player. When the job has ended, the
    /// player gets the rest and then finishes by itself.
    pub(super) fn play_finished_lines(&mut self, job_ended: bool) {
        if let (Some(more), Some(along), Some(session)) = (
            self.more.as_ref(),
            self.along.as_mut(),
            self.worker_session.as_ref(),
        ) && let Ok(session) = session.lock()
        {
            let ids = if job_ended {
                along.rest(session.book())
            } else {
                along.ready(session.book())
            };
            for id in ids {
                // A closed channel means playback was stopped.
                if let Ok(path) = session.audio_path(&id) {
                    let _ = more.send(PlayItem { id, path });
                }
            }
        }
        if job_ended {
            self.along = None;
            self.more = None;
        }
    }

    pub(super) fn toggle_playback(&mut self, state: &mut GuiState) {
        let paused = state.audio.generation.playback_paused;
        if state.audio.generation.live_streaming {
            if let Some(player) = self.live_player.as_ref() {
                if paused {
                    player.resume();
                } else {
                    player.pause();
                }
            }
        } else if let Some(player) = self.player.as_ref() {
            if paused {
                player.resume();
                // Poll again at once, or the Resumed report would wait for the next input.
                self.playback_paused = false;
            } else {
                player.pause();
            }
        }
    }

    pub(super) fn stop(&mut self, state: &mut GuiState) {
        if self.worker_busy() {
            self.send_worker(state, WorkerCmd::Stop);
        }
        self.more = None;
        if let Some(player) = self.player.as_ref() {
            player.stop();
        }
        if state.audio.generation.live_streaming {
            self.end_live_output();
        }
        state.audio.generation.live_streaming = false;
        state.audio.generation.playback_active = false;
        state.audio.generation.playback_paused = false;
        state.audio.generation.transport_status = "Stopped".into();
    }

    pub(super) fn stop_live(&mut self, state: &mut GuiState) {
        if self.worker_busy() {
            self.send_worker(state, WorkerCmd::Stop);
        }
        self.end_live_output();
        state.audio.generation.live_streaming = false;
        state.audio.generation.playback_active = false;
        state.audio.generation.playback_paused = false;
        state.audio.generation.transport_status = "Stopped".into();
    }

    /// Ends the live player: it clears the output and drops the lines it still holds. It used
    /// to be paused and kept, which played those lines at the next stream and woke 100 times
    /// a second meanwhile (15.5). The worker was told to stop first, so it sends no more.
    fn end_live_output(&mut self) {
        if let Some(player) = self.live_player.take() {
            player.shutdown();
        }
    }
}

pub(crate) fn real_output() -> Result<std::sync::Arc<dyn AudioOut>, String> {
    CpalOut::new("")
        .map(|output| std::sync::Arc::new(output) as std::sync::Arc<dyn AudioOut>)
        .map_err(|error| error.to_string())
}

#[cfg(test)]
#[path = "audio_gen_backend_playback_tests.rs"]
mod tests;
