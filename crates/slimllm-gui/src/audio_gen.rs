//! Headless controls state for generation, playback, streaming and export.

use std::path::PathBuf;

use slimllm_audio::export::{ExportOutcome, ExportProgress};
use slimllm_audio::worker::{GenState, Job, WorkerEvent};
use slimllm_core::audio_config::ExportFormat;
use slimllm_sound::PlayEvent;

#[path = "audio_gen_actions.rs"]
mod actions;
#[path = "audio_gen_next.rs"]
mod next;
pub use next::GenerateStep;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProgressColor {
    Neutral,
    Preparing,
    Processing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ExportState {
    Idle,
    Choosing,
    Exporting,
    Cancelling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenButtonState {
    pub generate_all: bool,
    pub generate_selected: bool,
    pub pause: bool,
    pub continue_generation: bool,
    pub regenerate_all: bool,
    pub stop: bool,
}

#[derive(Debug)]
pub struct AudioGenState {
    pub phase: GenState,
    pub progress_done: usize,
    pub progress_total: usize,
    pub regenerate_confirmation: bool,
    pub live_streaming: bool,
    pub export_state: ExportState,
    pub export_percent: u8,
    pub export_format: ExportFormat,
    pub playback_active: bool,
    pub playback_paused: bool,
    pub transport_status: String,
    pub current_line: Option<String>,
    /// The line the generation worker is speaking now (its row shows a spinner). Separate
    /// from `current_line`, which playback also moves.
    pub generating_line: Option<String>,
    /// First line-level synthesis error from the active job, retained after completion.
    pub line_error: Option<String>,
}

impl Default for AudioGenState {
    fn default() -> Self {
        Self {
            phase: GenState::Idle,
            progress_done: 0,
            progress_total: 0,
            regenerate_confirmation: false,
            live_streaming: false,
            export_state: ExportState::Idle,
            export_percent: 0,
            export_format: ExportFormat::Mp3,
            playback_active: false,
            playback_paused: false,
            transport_status: String::new(),
            current_line: None,
            generating_line: None,
            line_error: None,
        }
    }
}

impl AudioGenState {
    pub fn apply_worker_state(&mut self, phase: GenState) {
        self.phase = phase;
    }

    pub fn buttons(&self, has_selection: bool, ready: bool, exporting: bool) -> GenButtonState {
        let active = self.worker_active();
        let paused = matches!(self.phase, GenState::Paused);
        let can_start = ready && !active && !exporting;
        GenButtonState {
            generate_all: can_start,
            generate_selected: can_start && has_selection,
            pause: active && !paused,
            continue_generation: paused,
            regenerate_all: can_start,
            stop: active,
        }
    }

    pub fn progress_text(&self) -> String {
        match &self.phase {
            GenState::Idle => String::new(),
            GenState::Preparing => "Preparing".into(),
            GenState::Processing => {
                format!("Processing {}/{}", self.progress_done, self.progress_total)
            }
            GenState::Paused => "Paused".into(),
            GenState::Complete { failed } => worker::complete_message(failed),
        }
    }

    pub fn progress_color(&self) -> ProgressColor {
        match self.phase {
            GenState::Preparing => ProgressColor::Preparing,
            GenState::Processing => ProgressColor::Processing,
            GenState::Idle | GenState::Paused | GenState::Complete { .. } => ProgressColor::Neutral,
        }
    }

    pub fn worker_active(&self) -> bool {
        matches!(
            self.phase,
            GenState::Preparing | GenState::Processing | GenState::Paused
        )
    }

    pub fn exporting(&self) -> bool {
        self.export_state != ExportState::Idle
    }

    pub fn export_label(&self) -> String {
        match self.export_state {
            ExportState::Idle => "Export Audiobook".into(),
            ExportState::Choosing => "Choose Save Location...".into(),
            ExportState::Exporting => format!("Exporting {}%", self.export_percent),
            ExportState::Cancelling => "Cancelling...".into(),
        }
    }

    pub fn default_export_name(&self, book_name: &str) -> String {
        format!("{book_name}.{}", extension(self.export_format))
    }
}

#[derive(Debug)]
pub enum AudioGenAction {
    Start(Job),
    Pause,
    Continue,
    Stop,
    Play,
    TogglePlayback,
    StartLive { from: String },
    StopLive,
    ChooseExport,
    ExportTo(PathBuf),
    CancelExport,
}

use slimllm_audio::worker;

impl AudioGenAction {
    pub(crate) fn needs_worker(&self) -> bool {
        matches!(self, Self::Start(_) | Self::StartLive { .. })
    }
}

#[derive(Debug)]
pub enum AudioGenReply {
    Worker(WorkerEvent),
    Playback(PlayEvent),
    ExportStarted(PathBuf),
    ExportProgress(ExportProgress),
    ExportFinished(Result<ExportOutcome, String>),
    ExportDialogCancelled,
}

pub(crate) fn extension(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Mp3 => "mp3",
        ExportFormat::M4b => "m4b",
    }
}

pub(crate) fn format_label(format: ExportFormat) -> &'static str {
    match format {
        ExportFormat::Mp3 => "MP3",
        ExportFormat::M4b => "M4B",
    }
}

#[cfg(test)]
#[path = "audio_gen_tests.rs"]
mod tests;
