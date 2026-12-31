//! Play, Pause and Stop for the answer being read aloud, under its bubble. They are the
//! Audio tab's keys, made small.

use eframe::egui::{self, Id, Sense};

use crate::audio_metal::{Icon, KEY, Metal, Tone, metal_button};
use crate::state::{GuiState, Role};
use crate::theme::{self, Mode};
use crate::voice_state::VoiceCommand;
use slimllm_voice::runtime::VoiceState;

/// The keys as they stand, and the answer they belong to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Transport {
    /// The answer's place in the conversation.
    pub line: usize,
    paused: bool,
    speaking: bool,
    can_play: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Key {
    Play,
    Pause,
    Stop,
}

/// Where a key was drawn, so tests can find it.
pub(crate) fn key_id(key: Key) -> Id {
    Id::unique(("slimllm-voice-key", key as u8))
}

/// Draws the keys so they end at `right`, the bubble's edge (further on when the row is
/// already full there); returns the one that was pressed.
pub(crate) fn keys(ui: &mut egui::Ui, now: Transport, right: f32) -> Option<Key> {
    let width = 3.0 * KEY.x + 2.0 * theme::SP2;
    if ui.cursor().left() + width > ui.max_rect().right() {
        ui.end_row();
    }
    let room = right - width - ui.cursor().left();
    if room > 0.0 {
        ui.add_space(room);
    }
    let Transport {
        paused, speaking, ..
    } = now;
    ui.spacing_mut().item_spacing.x = theme::SP2;
    let lit = |on, mode| if on { mode } else { Mode::Idle };
    let mut pressed = None;
    for (key, tone, icon, mode, enabled, hint) in [
        (
            Key::Play,
            Tone::Green,
            Icon::Play,
            lit(speaking && !paused, Mode::Active),
            now.can_play,
            if paused {
                "Carry on reading"
            } else {
                "Read this answer aloud"
            },
        ),
        (
            Key::Pause,
            Tone::Gold,
            Icon::Pause,
            lit(paused, Mode::Paused),
            speaking || paused,
            if paused { "Carry on reading" } else { "Pause" },
        ),
        (
            Key::Stop,
            Tone::Red,
            Icon::Stop,
            lit(speaking || paused, Mode::Danger),
            speaking || paused,
            "Stop reading",
        ),
    ] {
        let face = Metal::new("", tone, icon).size(KEY).mode(mode);
        let button = metal_button(ui, face, enabled).on_hover_text(hint);
        ui.interact(button.rect, key_id(key), Sense::hover());
        if button.clicked() {
            pressed = Some(key);
        }
    }
    pressed
}

impl GuiState {
    /// The keys, while Voice is on and may speak. They sit under the last answer with text:
    /// it is the one being read, and the one Play reads again.
    pub(crate) fn transport(&self) -> Option<Transport> {
        if !self.voice.toggles_enabled() || !self.voice.prefs.speak {
            return None;
        }
        let line = self.last_answer_line()?;
        let paused = self.voice.speech_paused.is_some();
        let speaking = self
            .voice
            .ui
            .as_ref()
            .is_some_and(|ui| ui.state == VoiceState::Speaking);
        Some(Transport {
            line,
            paused,
            speaking,
            can_play: paused || (!speaking && self.streaming.is_none()),
        })
    }

    pub(crate) fn press_voice_key(&mut self, key: Key) {
        match key {
            Key::Play => self.voice_play(),
            Key::Pause => self.voice_toggle_pause(),
            Key::Stop => {
                self.voice_stop_speaking();
            }
        }
    }

    fn last_answer_line(&self) -> Option<usize> {
        self.lines
            .iter()
            .rposition(|line| line.role == Role::Assistant && !line.text.trim().is_empty())
    }

    /// The answer Play reads again; none while one is still arriving.
    fn last_answer(&self) -> Option<&str> {
        if self.streaming.is_some() {
            return None;
        }
        self.last_answer_line()
            .map(|line| self.lines[line].text.as_str())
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

#[cfg(test)]
#[path = "voice_transport_tests.rs"]
mod tests;
