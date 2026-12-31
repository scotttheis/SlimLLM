//! Voice in the desktop app (tasks 8.28 and 8.29): the plain state behind the Voice section and
//! the hands-free conversation. No egui types and no engines: the app turns [`VoiceCommand`]s
//! into calls on the runtime and feeds the runtime's events back through
//! [`GuiState::on_voice_event`]. That keeps every rule here testable without a sound card.

use slimllm_voice::runtime::{PauseReason, VoiceEvent, VoiceState};

use crate::prefs::VoicePrefs;
use crate::state::{Action, GuiState};

/// The sentence the Preview button speaks.
pub const PREVIEW_TEXT: &str = "Hello, this is how I sound.";

/// What the window asks of the voice runtime.
#[derive(Clone, Debug, PartialEq)]
pub enum VoiceCommand {
    Start,
    Stop,
    SetListen(bool),
    SetSpeak(bool),
    SetVoice(String),
    /// Ask for the user's voice samples folder and make voices from it.
    ChooseFolder,
    /// Hold the speech where it is, or carry on.
    SetSpeechPaused(bool),
    /// Assistant text only; tool blocks, results, resources and prompts never get here.
    Delta {
        request: u64,
        text: String,
    },
    EndAnswer(u64),
    StopSpeaking,
    Pause(PauseReason),
    Resume(PauseReason),
}

/// What the Voice section shows while the switch is on.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceUi {
    pub state: VoiceState,
    pub level: f32,
    pub error: Option<String>,
    pub settings_open: bool,
}

#[derive(Debug, Default)]
pub struct VoiceGui {
    /// `[voice] enabled` and the feature are both on: the section is shown at all.
    pub available: bool,
    /// `None` while the switch is off.
    pub ui: Option<VoiceUi>,
    pub prefs: VoicePrefs,
    /// Voice names for the picker (prepared voices, then stock voices).
    pub voices: Vec<String>,
    /// The avatar's own voice while the Assistant tab shows; goes before `prefs.voice`.
    pub(crate) avatar_voice: Option<String>,
    /// Voices are being made from the samples folder.
    pub adding: bool,
    /// What the last Folder choice did, in plain words.
    pub folder_note: String,
    /// The last request made before the user paused the speech; a newer one ends the pause.
    pub(crate) speech_paused: Option<u64>,
    /// Plain-words hints about missing model files.
    pub missing: Vec<String>,
    /// Turned on while needed models are still being fetched: they come first, then it starts.
    pub(crate) getting: bool,
    /// The needed model last asked for (so the same one is never asked for twice).
    pub(crate) asked: Option<String>,
    /// The model files changed: `setup_state` must run again before the start.
    pub(crate) refresh_setup: bool,
    pub input_devices: Vec<String>,
    pub output_devices: Vec<String>,
    pub(crate) commands: Vec<VoiceCommand>,
    paused: [bool; 3],
    /// A sentence that was being heard when an anonymous chat ended: it is not for the next one.
    drop_heard: bool,
    /// The input box as voice last left it (auto-send off). Only text that differs from this
    /// counts as typing, so dictating a second sentence does not pause the microphone.
    dictated: String,
}

fn slot(reason: PauseReason) -> usize {
    match reason {
        PauseReason::Answering => 0,
        PauseReason::Dialog => 1,
        PauseReason::Typing => 2,
    }
}

impl VoiceGui {
    #[must_use]
    pub fn is_on(&self) -> bool {
        self.ui.is_some()
    }

    pub(crate) fn running(&self) -> bool {
        self.ui
            .as_ref()
            .is_some_and(|u| !matches!(u.state, VoiceState::Off | VoiceState::Error(_)))
    }

    /// Listen and Speak cannot be flipped while the engines are loading.
    #[must_use]
    pub fn toggles_enabled(&self) -> bool {
        self.ui.as_ref().is_some_and(|u| {
            !matches!(
                &u.state,
                VoiceState::Loading | VoiceState::Error(_) | VoiceState::Off
            )
        })
    }

    pub fn set_on(&mut self, on: bool) {
        if on == self.is_on() || (on && !self.available) {
            return;
        }
        self.paused = [false; 3];
        self.speech_paused = None;
        if on {
            self.ui = Some(VoiceUi {
                state: VoiceState::Loading,
                level: 0.0,
                error: None,
                settings_open: false,
            });
            self.commands.push(VoiceCommand::Start);
        } else {
            self.ui = None;
            self.commands.push(VoiceCommand::Stop);
        }
    }

    pub fn set_listen(&mut self, on: bool) {
        self.prefs.listen = on;
        if self.toggles_enabled() {
            self.commands.push(VoiceCommand::SetListen(on));
        }
    }

    pub fn set_speak(&mut self, on: bool) {
        self.prefs.speak = on;
        self.speech_paused = None;
        if self.toggles_enabled() {
            self.commands.push(VoiceCommand::SetSpeak(on));
        }
    }

    pub fn set_auto_send(&mut self, on: bool) {
        self.prefs.auto_send = on;
    }

    /// The picker's choice; it is remembered and used by Preview and by every answer.
    pub fn set_voice(&mut self, name: &str) {
        self.prefs.voice = name.to_string();
        if self.running() {
            let now = self.speaking_voice().to_string();
            self.commands.push(VoiceCommand::SetVoice(now));
        }
    }

    /// Speaks [`PREVIEW_TEXT`] in the chosen voice. `request` must be a fresh request id.
    pub fn preview(&mut self, request: u64) {
        if !self.running() || !self.prefs.speak {
            return;
        }
        let voice = self.speaking_voice().to_string();
        self.commands.push(VoiceCommand::SetVoice(voice));
        self.commands.push(VoiceCommand::Delta {
            request,
            text: PREVIEW_TEXT.to_string(),
        });
        self.commands.push(VoiceCommand::EndAnswer(request));
    }

    pub fn take_commands(&mut self) -> Vec<VoiceCommand> {
        std::mem::take(&mut self.commands)
    }

    /// An anonymous chat ended: words that wait to be spoken, or were heard, are dropped.
    pub(crate) fn forget(&mut self) {
        self.commands
            .retain(|c| !matches!(c, VoiceCommand::Delta { .. } | VoiceCommand::EndAnswer(_)));
        self.dictated.clear();
        self.drop_heard = self
            .ui
            .as_ref()
            .is_some_and(|ui| matches!(ui.state, VoiceState::Hearing | VoiceState::Transcribing));
    }

    /// Something is being said now, as far as the window knows.
    pub(crate) fn is_speaking(&self) -> bool {
        let ui = self.ui.as_ref();
        ui.is_some_and(|ui| ui.state == VoiceState::Speaking)
    }

    fn speaking_enabled(&self) -> bool {
        self.running() && self.prefs.speak
    }

    fn pause_if_changed(&mut self, reason: PauseReason, wanted: bool) {
        if self.paused[slot(reason)] != wanted {
            self.paused[slot(reason)] = wanted;
            self.commands.push(if wanted {
                VoiceCommand::Pause(reason)
            } else {
                VoiceCommand::Resume(reason)
            });
        }
    }

    fn set_error(&mut self, message: String) {
        if let Some(ui) = self.ui.as_mut() {
            ui.error = Some(message);
        }
    }
}

impl GuiState {
    /// Answer text goes to the speakers as it arrives (sentence by sentence in the runtime).
    pub(crate) fn voice_speak_delta(&mut self, text: &str) {
        if let Some(request) = self.streaming.filter(|_| self.voice.speaking_enabled()) {
            self.voice.speech_paused = self.voice.speech_paused.filter(|at| request <= *at);
            self.voice.commands.push(VoiceCommand::Delta {
                request,
                text: text.to_string(),
            });
        }
    }

    /// The answer is complete (or was cut): speak whatever is left.
    pub(crate) fn voice_end_answer(&mut self, request: Option<u64>) {
        if let Some(request) = request.filter(|_| self.voice.speaking_enabled()) {
            self.voice.commands.push(VoiceCommand::EndAnswer(request));
        }
    }

    /// Esc, Stop, a new chat or another model: silence at once, even after the answer ended.
    /// Returns whether the window believes something was being spoken.
    pub(crate) fn voice_stop_speaking(&mut self) -> bool {
        let speaking = self.voice.is_speaking();
        self.voice.speech_paused = None;
        if self.voice.running() {
            self.voice.commands.push(VoiceCommand::StopSpeaking);
        }
        speaking
    }

    /// The Folder button.
    pub fn voice_choose_folder(&mut self) {
        self.voice.commands.push(VoiceCommand::ChooseFolder);
    }

    /// A fresh request id for the Preview button (ids only ever go up).
    pub fn voice_preview(&mut self) {
        self.next_id += 1;
        let id = self.next_id;
        self.voice.preview(id);
    }

    /// Called every frame: listening pauses while an answer streams, a dialog is open, or
    /// there is typed text waiting in the input box.
    pub fn sync_voice_pauses(&mut self) {
        if !self.voice.running() {
            return;
        }
        let dialog = self.voice_dialog_open();
        let typing = !self.input.trim().is_empty() && self.input != self.voice.dictated;
        let answering = self.streaming.is_some();
        self.voice
            .pause_if_changed(PauseReason::Answering, answering);
        self.voice.pause_if_changed(PauseReason::Dialog, dialog);
        self.voice.pause_if_changed(PauseReason::Typing, typing);
    }

    /// An event from the runtime. A heard sentence is sent (auto-send) or added to the input
    /// box; it is dropped while a dialog is open, because voice never answers a dialog.
    pub fn on_voice_event(&mut self, event: VoiceEvent) -> Option<Action> {
        match event {
            VoiceEvent::State(state) => {
                if matches!(state, VoiceState::Hearing) {
                    self.voice.drop_heard = false;
                }
                if self.voice.ui.is_some() {
                    if matches!(state, VoiceState::Off) {
                        let failed = self
                            .voice
                            .ui
                            .as_ref()
                            .is_some_and(|ui| matches!(&ui.state, VoiceState::Error(_)));
                        if !failed {
                            self.voice.ui = None;
                            self.voice.paused = [false; 3];
                        }
                    } else if let Some(ui) = self.voice.ui.as_mut() {
                        ui.state = state;
                    }
                }
                None
            }
            VoiceEvent::MicLevel(level) => {
                if let Some(ui) = self.voice.ui.as_mut() {
                    ui.level = level;
                }
                None
            }
            VoiceEvent::Error(message) => {
                tracing::error!(action = "voice", "desktop app: {message}");
                self.voice.set_error(message);
                None
            }
            VoiceEvent::Transcript(text) => self.on_transcript(&text),
        }
    }

    fn on_transcript(&mut self, text: &str) -> Option<Action> {
        if std::mem::take(&mut self.voice.drop_heard) {
            return None;
        }
        let text = text.trim();
        let dialog = self.voice_dialog_open();
        let speaking = self.voice.is_speaking();
        if text.is_empty() || dialog || speaking || !self.voice.is_on() {
            return None;
        }
        let input_empty = self.input.trim().is_empty();
        if self.voice.prefs.auto_send && input_empty && self.streaming.is_none() {
            self.input = text.to_string();
            // If sending is refused (for instance the GPU is busy) the text stays in the box.
            return self.submit();
        }
        if !input_empty {
            self.input.push(' ');
        }
        self.input.push_str(text);
        self.voice.dictated.clone_from(&self.input);
        None
    }

    /// A window that waits for the user's answer is open. Listening pauses, and anything
    /// heard is dropped: voice never answers a dialog (Rule 16).
    fn voice_dialog_open(&self) -> bool {
        let audio = {
            #[cfg(feature = "audio")]
            {
                self.audio.confirm_modal.is_some()
                    || self.audio.book.clear_lines_confirmation
                    || self.audio.generation.regenerate_confirmation
            }
            #[cfg(not(feature = "audio"))]
            {
                false
            }
        };
        self.tools.approval.is_some() || self.server_requests.active.is_some() || audio
    }
}

/// The state line under the switch.
#[must_use]
pub fn state_line(state: &VoiceState) -> String {
    match state {
        VoiceState::Off => "Off".to_string(),
        VoiceState::Loading => "Loading the voice models...".to_string(),
        VoiceState::Ready => "Ready".to_string(),
        VoiceState::Listening => "Listening".to_string(),
        VoiceState::Hearing => "Hearing you...".to_string(),
        VoiceState::Transcribing => "Working out what you said...".to_string(),
        VoiceState::Speaking => "Speaking (Esc stops)".to_string(),
        VoiceState::Paused => "Paused while you type or the AI answers".to_string(),
        VoiceState::Error(message) => format!("Problem: {message}"),
    }
}

#[cfg(test)]
#[path = "voice_state_tests.rs"]
mod tests;

/// Screenshot helper (`SLIMLLM_GUI_SHOT_VOICE=demo`): Voice on and listening, with sample voices,
/// a conversation and a settings section open. Nothing is started.
pub fn install_demo(state: &mut GuiState) {
    state.voice.available = true;
    state.voice.voices = ["FemaleWoman01", "MaleMan01", "alba", "marius"]
        .map(String::from)
        .to_vec();
    state.voice.prefs.voice = "FemaleWoman01".into();
    state.voice.input_devices = vec!["Microphone (Realtek USB2.0 Audio)".into()];
    state.voice.output_devices = vec!["Speakers (High Definition Audio Device)".into()];
    state.voice.ui = Some(VoiceUi {
        state: VoiceState::Hearing,
        level: 0.55,
        error: None,
        settings_open: true,
    });
    state.lines.clear();
    state.push(
        crate::state::Role::User,
        "What is a good name for a lighthouse cat?",
    );
    state.push(
        crate::state::Role::Assistant,
        "How about Beacon? Cats on lighthouses tend to be good at keeping watch.",
    );
}
