//! State transitions and reply handling for Audio generation controls.

use std::collections::HashSet;
use std::path::PathBuf;

use slimllm_audio::book::LineStatus;
use slimllm_audio::export::ExportOutcome;
use slimllm_audio::worker::{self, GenState, Job, WorkerEvent};

use super::{AudioGenAction, AudioGenReply, ExportState};
use crate::audio_state::{AudioAction, AudioState};
use crate::state::{Action, GuiState};

impl AudioState {
    pub fn request_generate_all(&mut self) -> Option<Action> {
        self.request_job(Job::GenerateAll)
    }

    pub fn request_generate_selected(&mut self) -> Option<Action> {
        if self.book.selection.is_empty() {
            return None;
        }
        let ids = self
            .book
            .rows
            .iter()
            .filter(|row| self.book.selection.contains(&row.line_id))
            .map(|row| row.line_id.clone())
            .collect();
        self.request_job(Job::GenerateSelected(ids))
    }

    pub fn request_regenerate_all(&mut self) -> Option<Action> {
        if self
            .check_generation_ready_for(&Job::RegenerateAll)
            .is_err()
        {
            return None;
        }
        if self.generating || self.generation.exporting() {
            return None;
        }
        self.generation.regenerate_confirmation = true;
        None
    }

    pub fn confirm_regenerate_all(&mut self, confirm: bool) -> Option<Action> {
        self.generation.regenerate_confirmation = false;
        confirm
            .then(|| self.request_job(Job::RegenerateAll))
            .flatten()
    }

    pub fn cancel_regenerate_all(&mut self) {
        self.generation.regenerate_confirmation = false;
    }

    pub fn request_regenerate_line(&mut self, line_id: &str) -> Option<Action> {
        if self
            .check_generation_ready_for(&Job::Regen(line_id.to_owned()))
            .is_err()
            || self.generating
            || self.generation.exporting()
        {
            return None;
        }
        if !self.book.rows.iter().any(|row| row.line_id == line_id) {
            self.book.message = Some("The line is no longer in this book.".into());
            return None;
        }
        self.start_job_state();
        Some(generation_action(AudioGenAction::Start(Job::Regen(
            line_id.to_owned(),
        ))))
    }

    pub fn request_pause_generation(&mut self) -> Option<Action> {
        (self.generating && !matches!(self.generation.phase, GenState::Paused))
            .then(|| generation_action(AudioGenAction::Pause))
    }

    pub fn request_continue_generation(&mut self) -> Option<Action> {
        matches!(self.generation.phase, GenState::Paused)
            .then(|| generation_action(AudioGenAction::Continue))
    }

    pub fn request_stop(&mut self) -> Option<Action> {
        (self.generating || self.generation.playback_active || self.generation.live_streaming)
            .then(|| generation_action(AudioGenAction::Stop))
    }

    pub fn request_play(&mut self) -> Option<Action> {
        if self.generation.playback_active {
            return self
                .generation
                .playback_paused
                .then(|| generation_action(AudioGenAction::TogglePlayback));
        }
        if self.book.session.is_none() {
            self.book.message = Some("Open a book first".into());
            return None;
        }
        Some(generation_action(AudioGenAction::Play))
    }

    pub fn request_toggle_playback(&mut self) -> Option<Action> {
        self.generation
            .playback_active
            .then(|| generation_action(AudioGenAction::TogglePlayback))
    }

    pub fn request_live_stream(&mut self) -> Option<Action> {
        if self.generation.live_streaming {
            self.generation.live_streaming = false;
            return Some(generation_action(AudioGenAction::StopLive));
        }
        if self.generating {
            self.book.message = Some("Pause generation first".into());
            return None;
        }
        if self.generation.exporting() {
            self.book.message = Some("Export is in progress".into());
            return None;
        }
        if self.loaded_model.is_none() {
            self.book.message = Some("Load an Audio model first".into());
            return None;
        }
        if self.book.session.is_none() {
            self.book.message = Some("Open a book first".into());
            return None;
        }
        let from = self
            .book
            .rows
            .iter()
            .find(|row| self.book.selection.contains(&row.line_id))
            .or_else(|| self.book.rows.first())
            .map(|row| row.line_id.clone());
        let Some(from) = from else {
            self.book.message = Some("No lines to stream".into());
            return None;
        };
        if self
            .check_generation_ready_for(&Job::LiveStream { from: from.clone() })
            .is_err()
        {
            return None;
        }
        self.start_job_state();
        self.generation.live_streaming = true;
        Some(generation_action(AudioGenAction::StartLive { from }))
    }

    pub fn request_export_dialog(&mut self) -> Option<Action> {
        if self.generating {
            self.book.message = Some("Pause generation first".into());
            return None;
        }
        if self.generation.exporting() {
            return self.request_cancel_export();
        }
        if self.book.session.is_none() {
            self.book.message = Some("Open a book first".into());
            return None;
        }
        if !self
            .book
            .rows
            .iter()
            .any(|row| row.status == LineStatus::Done)
        {
            self.book.message = Some("No generated audio to export".into());
            return None;
        }
        self.book.message = None;
        self.generation.export_state = ExportState::Choosing;
        self.generation.export_percent = 0;
        Some(generation_action(AudioGenAction::ChooseExport))
    }

    pub fn request_export_to(&mut self, path: PathBuf) -> Option<Action> {
        if self.generating {
            self.book.message = Some("Pause generation first".into());
            return None;
        }
        if self.book.session.is_none() {
            self.book.message = Some("Open a book first".into());
            return None;
        }
        if !self
            .book
            .rows
            .iter()
            .any(|row| row.status == LineStatus::Done)
        {
            self.book.message = Some("No generated audio to export".into());
            return None;
        }
        self.generation.export_state = ExportState::Exporting;
        self.generation.export_percent = 0;
        self.book.message = None;
        Some(generation_action(AudioGenAction::ExportTo(path)))
    }

    pub fn request_cancel_export(&mut self) -> Option<Action> {
        match self.generation.export_state {
            ExportState::Choosing | ExportState::Exporting => {
                self.generation.export_state = ExportState::Cancelling;
                Some(generation_action(AudioGenAction::CancelExport))
            }
            ExportState::Idle | ExportState::Cancelling => None,
        }
    }

    fn request_job(&mut self, job: Job) -> Option<Action> {
        if self.generation.exporting() {
            self.book.message = Some("Export is in progress".into());
            return None;
        }
        if self.generating || self.check_generation_ready_for(&job).is_err() {
            return None;
        }
        self.start_job_state();
        Some(generation_action(AudioGenAction::Start(job)))
    }

    fn check_generation_ready_for(&mut self, job: &Job) -> Result<(), ()> {
        if self.loaded_model.is_none() {
            self.book.message = Some("Load an Audio model first".into());
            return Err(());
        }
        if self.book.session.is_none() {
            self.book.message = Some("Open a book first".into());
            return Err(());
        }
        let loaded_engine = self.narrators.loaded_engine.as_deref();
        let assigned: HashSet<&str> = self
            .narrators
            .narrators
            .iter()
            .filter(|narrator| Some(narrator.engine.as_str()) == loaded_engine)
            .map(|narrator| narrator.name.as_str())
            .collect();
        let default_available = !self.narrators.presets.is_empty();
        let target_rows: Vec<_> = match job {
            Job::GenerateAll => self
                .book
                .rows
                .iter()
                .filter(|row| row.status != LineStatus::Done)
                .collect(),
            Job::GenerateSelected(ids) => self
                .book
                .rows
                .iter()
                .filter(|row| ids.contains(&row.line_id) && row.status != LineStatus::Done)
                .collect(),
            Job::Regen(id) => self
                .book
                .rows
                .iter()
                .filter(|row| row.line_id == *id)
                .collect(),
            Job::RegenerateAll => self.book.rows.iter().collect(),
            Job::LiveStream { from } => self
                .book
                .rows
                .iter()
                .position(|row| row.line_id == *from)
                .map_or_else(Vec::new, |start| {
                    self.book.rows.iter().skip(start).collect()
                }),
        };
        if let Some(line_id) = target_rows
            .into_iter()
            .find(|row| {
                !row.text.trim().is_empty()
                    && match row.narrator.as_deref() {
                        Some(name) => !assigned.contains(name),
                        None => !default_available,
                    }
            })
            .map(|row| row.line_id.clone())
        {
            self.book.message = Some(if assigned.is_empty() && !default_available {
                if self.narrators.loaded_engine.as_deref() == Some("qwen3-tts-clone") {
                    "Qwen3-TTS Base has no built-in voice. Add a narrator from a reference WAV clip in Tools > Manage Narrators before generating.".into()
                } else {
                    "No narrator is available. Add one in Tools > Manage Narrators or choose a model with built-in voices.".into()
                }
            } else {
                format!("Choose an available narrator for line {line_id} before generating.")
            });
            return Err(());
        }
        Ok(())
    }

    fn start_job_state(&mut self) {
        self.generating = true;
        self.generation.phase = GenState::Preparing;
        self.generation.progress_done = 0;
        self.generation.progress_total = 0;
        self.generation.current_line = None;
        self.generation.generating_line = None;
        self.generation.line_error = None;
        self.generation.live_streaming = false;
        self.book.message = None;
    }
}

impl GuiState {
    pub(crate) fn on_audio_gen_reply(&mut self, reply: AudioGenReply) {
        match reply {
            AudioGenReply::Worker(event) => self.on_worker_event(event),
            AudioGenReply::Playback(event) => self.on_play_event(event),
            AudioGenReply::ExportStarted(_) => {
                self.audio.generation.export_state = ExportState::Exporting;
                self.audio.book.message = None;
            }
            AudioGenReply::ExportProgress(progress) => {
                self.audio.generation.export_state = ExportState::Exporting;
                self.audio.generation.export_percent =
                    (progress.fraction.clamp(0.0, 1.0) * 100.0).round() as u8;
            }
            AudioGenReply::ExportFinished(result) => {
                self.audio.generation.export_state = ExportState::Idle;
                self.audio.generation.export_percent = 0;
                self.audio.book.message = Some(match result {
                    Ok(ExportOutcome::Completed(report)) => {
                        format!("Saved to {}", report.output.display())
                    }
                    Ok(ExportOutcome::Cancelled) => "Export cancelled".into(),
                    Err(error) => error,
                });
            }
            AudioGenReply::ExportDialogCancelled => {
                self.audio.generation.export_state = ExportState::Idle;
                self.audio.generation.export_percent = 0;
            }
        }
    }

    fn on_worker_event(&mut self, event: WorkerEvent) {
        match event {
            WorkerEvent::LineStarted(id) => {
                self.audio.generation.generating_line = Some(id.clone());
                self.audio.generation.current_line = Some(id);
            }
            WorkerEvent::LineDone { id, .. } | WorkerEvent::LineSkipped(id) => {
                if self.audio.generation.generating_line.as_deref() == Some(id.as_str()) {
                    self.audio.generation.generating_line = None;
                }
                self.audio.book.refresh_worker_line(&id);
            }
            WorkerEvent::Progress { done, total } => {
                self.audio.generation.progress_done = done;
                self.audio.generation.progress_total = total;
            }
            WorkerEvent::State(phase) => {
                self.audio.generating =
                    !matches!(phase, GenState::Idle | GenState::Complete { .. });
                self.audio.generation.live_streaming =
                    self.audio.generation.live_streaming && self.audio.generating;
                if !self.audio.generating {
                    self.audio.generation.generating_line = None;
                }
                if let GenState::Complete { failed } = &phase {
                    let summary = worker::complete_message(failed);
                    self.audio.book.message = Some(match self.audio.generation.line_error.take() {
                        Some(error) => format!("{summary}. {error}"),
                        None => summary,
                    });
                }
                self.audio.generation.apply_worker_state(phase);
            }
            WorkerEvent::LineFailed { id, error } => {
                tracing::error!(line = %id, action = "audio generation", "desktop app: {error}");
                if self.audio.generation.line_error.is_none() {
                    self.audio.generation.line_error = Some(format!("Line {id}: {error}"));
                }
                if self.audio.generation.generating_line.as_deref() == Some(id.as_str()) {
                    self.audio.generation.generating_line = None;
                }
                self.audio.book.refresh_worker_line(&id);
            }
            WorkerEvent::Error(error) => {
                tracing::error!(action = "audio generation", "desktop app: {error}");
                self.audio.book.message = Some(error);
            }
        }
    }

    fn on_play_event(&mut self, event: slimllm_sound::PlayEvent) {
        use slimllm_sound::PlayEvent;

        match event {
            PlayEvent::LineStarted(id) => {
                self.audio.generation.transport_status = format!("Playing line {id}");
                self.audio.generation.current_line = Some(id);
            }
            PlayEvent::LineFailed { id, error } => {
                self.audio.book.message = Some(format!("Line {id}: {error}"));
            }
            PlayEvent::LineFinished(_) => {}
            PlayEvent::Paused => self.audio.generation.playback_paused = true,
            PlayEvent::Resumed => self.audio.generation.playback_paused = false,
            PlayEvent::Stopped => {
                self.audio.generation.playback_active = false;
                self.audio.generation.playback_paused = false;
                self.audio.generation.transport_status = "Stopped".into();
            }
            PlayEvent::Finished => {
                self.audio.generation.playback_active = false;
                self.audio.generation.playback_paused = false;
                self.audio.generation.transport_status = "Playback finished".into();
            }
        }
    }
}

fn generation_action(action: AudioGenAction) -> Action {
    Action::Audio(AudioAction::Gen(action))
}

#[cfg(test)]
#[path = "audio_gen_actions_tests.rs"]
mod tests;
