//! Play, Pause and Stop for the answer being read aloud, beside the Voice switch. They are
//! the Audio tab's keys, made small.

use eframe::egui::{self, vec2};

use crate::audio_metal::{Icon, Metal, Tone, metal_button};
use crate::state::{GuiState, Role};
use crate::theme::{self, Mode};
use crate::voice_state::VoiceCommand;
use slimllm_voice::runtime::VoiceState;

pub(crate) fn buttons(ui: &mut egui::Ui, state: &mut GuiState) {
    let speak = state.voice.toggles_enabled() && state.voice.prefs.speak;
    if !speak {
        return;
    }
    let paused = state.voice.speech_paused.is_some();
    let speaking = state
        .voice
        .ui
        .as_ref()
        .is_some_and(|u| u.state == VoiceState::Speaking);
    let can_play = paused || (!speaking && state.last_answer().is_some());
    ui.spacing_mut().item_spacing.x = theme::SP2;
    let key = |tone, icon| Metal::new("", tone, icon).size(vec2(30.0, 24.0));
    let play = metal_button(
        ui,
        key(Tone::Green, Icon::Play).mode(if speaking && !paused {
            Mode::Active
        } else {
            Mode::Idle
        }),
        can_play,
    )
    .on_hover_text(if paused {
        "Carry on reading"
    } else {
        "Read the last answer again"
    });
    if play.clicked() {
        state.voice_play();
    }
    let pause = metal_button(
        ui,
        key(Tone::Gold, Icon::Pause).mode(if paused { Mode::Paused } else { Mode::Idle }),
        speaking || paused,
    )
    .on_hover_text(if paused { "Carry on reading" } else { "Pause" });
    if pause.clicked() {
        state.voice_toggle_pause();
    }
    let stop = metal_button(
        ui,
        key(Tone::Red, Icon::Stop).mode(if speaking || paused {
            Mode::Danger
        } else {
            Mode::Idle
        }),
        speaking || paused,
    )
    .on_hover_text("Stop reading");
    if stop.clicked() {
        state.voice_stop_speaking();
    }
}

impl GuiState {
    /// The answer Play reads again; none while one is still arriving.
    fn last_answer(&self) -> Option<&str> {
        if self.streaming.is_some() {
            return None;
        }
        self.lines
            .iter()
            .rev()
            .find(|line| line.role == Role::Assistant && !line.text.trim().is_empty())
            .map(|line| line.text.as_str())
    }

    pub(crate) fn voice_toggle_pause(&mut self) {
        let pause = self.voice.speech_paused.is_none();
        self.voice.speech_paused = pause.then_some(self.next_id);
        self.voice
            .commands
            .push(VoiceCommand::SetSpeechPaused(pause));
    }

    /// Carries on after a pause; otherwise reads the last answer again.
    pub(crate) fn voice_play(&mut self) {
        if self.voice.speech_paused.is_some() {
            self.voice_toggle_pause();
            return;
        }
        let Some(text) = self.last_answer().map(str::to_string) else {
            return;
        };
        self.next_id += 1;
        let request = self.next_id;
        self.voice
            .commands
            .push(VoiceCommand::Delta { request, text });
        self.voice.commands.push(VoiceCommand::EndAnswer(request));
    }
}
