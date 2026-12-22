//! Audio MCP runtime state refresh and busy guards.

use super::*;

impl AudioState {
    pub(super) fn refresh_playback(&mut self) {
        let mode = self.playback.mode.as_deref();
        let events = match mode {
            Some("files") => self
                .player
                .as_ref()
                .map(|player| player.events().try_iter().collect::<Vec<_>>())
                .unwrap_or_default(),
            Some("live") => self
                .live_player
                .as_ref()
                .map(|player| player.events().try_iter().collect::<Vec<_>>())
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        for event in events {
            match event {
                PlayEvent::LineStarted(id) => {
                    self.playback.active = true;
                    self.playback.current_line_id = Some(id);
                    self.playback.state = if self.playback.paused {
                        "paused".into()
                    } else {
                        "playing".into()
                    };
                }
                PlayEvent::LineFinished(id) => {
                    self.playback.done = self.playback.done.saturating_add(1);
                    if self.playback.current_line_id.as_deref() == Some(&id) {
                        self.playback.current_line_id = None;
                    }
                }
                PlayEvent::LineFailed { id, error } => {
                    self.playback.done = self.playback.done.saturating_add(1);
                    self.playback.error = Some(format!("line {id}: {error}"));
                    if self.playback.current_line_id.as_deref() == Some(&id) {
                        self.playback.current_line_id = None;
                    }
                }
                PlayEvent::Paused => {
                    self.playback.paused = true;
                    self.playback.state = "paused".into();
                }
                PlayEvent::Resumed => {
                    self.playback.paused = false;
                    self.playback.state = "playing".into();
                }
                PlayEvent::Stopped => {
                    self.playback.active = false;
                    self.playback.paused = false;
                    self.playback.state = "stopped".into();
                    self.playback.current_line_id = None;
                }
                PlayEvent::Finished => {
                    self.playback.active = false;
                    self.playback.paused = false;
                    self.playback.state = "finished".into();
                    self.playback.current_line_id = None;
                }
            }
        }
    }

    pub(super) fn refresh_worker(&mut self) {
        let events = if let Some(worker) = &self.worker {
            let mut events = Vec::new();
            while let Ok(event) = worker.events().try_recv() {
                events.push(event);
            }
            events
        } else {
            Vec::new()
        };
        for event in events {
            match event {
                WorkerEvent::Progress { done, total } => {
                    self.generation.done = done;
                    self.generation.total = total;
                }
                WorkerEvent::State(state) => match state {
                    GenState::Idle => self.generation.state = "idle".into(),
                    GenState::Preparing => self.generation.state = "preparing".into(),
                    GenState::Processing => self.generation.state = "processing".into(),
                    GenState::Paused => self.generation.state = "paused".into(),
                    GenState::Complete { failed } => {
                        self.generation.state = "complete".into();
                        self.generation.failed = failed;
                    }
                },
                WorkerEvent::Error(error) => self.generation.error = Some(error),
                WorkerEvent::LineFailed { id, error } => {
                    self.generation.error = Some(format!("line {id}: {error}"));
                }
                WorkerEvent::LineStarted(_)
                | WorkerEvent::LineDone { .. }
                | WorkerEvent::LineSkipped(_) => {}
            }
        }
    }

    pub(super) fn refresh_export(&mut self) {
        let finished = self
            .export
            .as_ref()
            .and_then(|task| task.thread.as_ref())
            .is_some_and(JoinHandle::is_finished);
        if !finished {
            return;
        }
        if let Some(mut task) = self.export.take() {
            if let Some(thread) = task.thread.take()
                && thread.join().is_err()
            {
                self.last_export = Some("Audio export thread exited unexpectedly.".into());
                return;
            }
            self.last_export = task
                .result
                .lock()
                .ok()
                .and_then(|result| result.clone())
                .or_else(|| Some("Audio export finished without a result.".into()));
        }
    }
}

/// Refusal while generation runs. `starting` also covers the few seconds in which a job
/// loads its model or gives the GPU back to Chat, when `generation.active` is already
/// false: agents read "wait for generation to finish" as a stuck state (14.5).
pub(super) fn busy_message(state: &AudioState, action: &str) -> String {
    if state.starting {
        format!(
            "Audio is still starting or finishing a job (loading a speech model or giving the GPU back to Chat). Call audio_status with wait_seconds to wait for it, then try {action} again."
        )
    } else {
        format!("Wait for Audio generation to pause or finish before {action}.")
    }
}

pub(super) fn ensure_book_can_change(state: &AudioState) -> Result<(), String> {
    if state.starting || state.worker.as_ref().is_some_and(WorkerHandle::is_busy) {
        return Err(busy_message(state, "changing the book"));
    }
    if state.export.is_some() {
        return Err("Wait for the Audio export to finish before changing the open book.".into());
    }
    if state.playback.active {
        return Err("Stop Audio playback before changing the open book.".into());
    }
    Ok(())
}

pub(super) fn say_is_active(state: &AudioState) -> bool {
    state.say_task.as_ref().is_some_and(|task| {
        task.progress
            .lock()
            .map_or(true, |progress| progress.active)
    })
}

pub(super) fn set_say_state(progress: &Arc<StdMutex<SayProgress>>, state: &str) {
    if let Ok(mut progress) = progress.lock() {
        progress.state = state.to_owned();
        progress.message = None;
    }
}

pub(super) fn finish_say(
    progress: &Arc<StdMutex<SayProgress>>,
    state: &str,
    error: Option<String>,
    message: Option<String>,
) {
    if let Ok(mut progress) = progress.lock() {
        progress.active = false;
        progress.state = state.to_owned();
        progress.error = error;
        progress.message = message;
    }
}
