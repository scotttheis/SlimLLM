//! Connects the window's [`VoiceCommand`]s to a real [`VoiceRuntime`] and brings its events back
//! (tasks 8.28 and 8.29). The runtime exists only while the Voice switch is on.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use slimllm_avatar::speech::Cue;
use slimllm_core::voice_config::VoiceConfig;
use slimllm_voice::manifest::{Manifest, model_folder};
use slimllm_voice::prepare::{EncoderFactory, list_prepared};
use slimllm_voice::runtime::{VoiceEvent, VoiceRuntime};
use slimllm_voice::settings::VoiceSettings;
use slimllm_voice::traits::{EngineFactory, VoiceId};

use crate::state::{Action, GuiState};
use crate::voice_state::VoiceCommand;

/// Everything the window needs to run Voice when the user turns it on in Chat.
pub struct VoiceOptions {
    pub config: VoiceConfig,
    pub data_dir: PathBuf,
    pub install_dir: PathBuf,
    pub factory: Arc<dyn EngineFactory>,
    /// The configuration file the chosen samples folder is saved in.
    pub config_path: Option<PathBuf>,
    /// Makes voices from the user's samples.
    pub encoder: EncoderFactory,
}

pub struct VoiceBackend {
    options: VoiceOptions,
    runtime: Option<VoiceRuntime>,
    events: Option<Receiver<VoiceEvent>>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Runtimes switched off by the user, stopping on their own threads so the window never
    /// waits for them; window close joins them.
    stopping: Vec<std::thread::JoinHandle<()>>,
    /// Voices being made from the samples folder.
    adding: Option<Receiver<String>>,
}

/// Models Voice needs before it can start, and the plain-words hint when one is missing.
const NEEDED: [(&str, &str); 3] = [
    ("pocket-tts", "speaking"),
    ("moonshine-base-en", "listening"),
    ("silero-vad", "hearing when you talk"),
];

impl VoiceBackend {
    pub fn new(options: VoiceOptions, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            options,
            runtime: None,
            events: None,
            wake,
            adding: None,
            stopping: Vec::new(),
        }
    }

    /// Makes the Chat Voice controls available and fills their lists and hints without loading
    /// models or opening the microphone.
    pub fn setup_state(&self, state: &mut GuiState) {
        let config = &self.options.config;
        let models = config.resolve_models_dir(&self.options.install_dir);
        let voices_dir = config.resolve_voices_dir(&self.options.data_dir);
        let places = slimllm_core::models::places::Places::load(&self.options.data_dir);
        state.voice.available = true;
        let mut voices = list_prepared(&voices_dir);
        for stock in list_prepared(&model_folder("pocket-tts", &models, &places).join("embeddings"))
        {
            if !voices.contains(&stock) {
                voices.push(stock);
            }
        }
        state.voice.voices = voices;
        state.voice.input_devices = slimllm_voice::sound::input_device_names();
        state.voice.output_devices = slimllm_voice::sound::output_device_names();
        state.voice.missing = missing_hints(&models, &places, state.voice.voices.is_empty());
    }

    fn start(&mut self, state: &GuiState) {
        let prefs = &state.voice.prefs;
        let mut config = self.options.config.clone();
        if !prefs.input_device.is_empty() {
            config.input_device = prefs.input_device.clone();
        }
        if !prefs.output_device.is_empty() {
            config.output_device = prefs.output_device.clone();
        }
        if prefs.silence_ms > 0 {
            config.silence_ms = prefs.silence_ms;
        }
        let settings = VoiceSettings {
            on: true,
            listen: prefs.listen,
            speak: prefs.speak,
            voice: state.voice.speaking_voice().to_string(),
            auto_send: prefs.auto_send,
        };
        let (tx, rx) = mpsc::channel();
        let wake = self.wake.clone();
        self.runtime = Some(VoiceRuntime::start(
            config,
            settings,
            self.options.factory.clone(),
            tx,
            Box::new(move || wake()),
        ));
        self.events = Some(rx);
    }

    /// Applies commands the window queued.
    pub fn flush(&mut self, state: &mut GuiState) {
        if std::mem::take(&mut state.voice.refresh_setup) {
            self.setup_state(state);
        }
        state.sync_avatar_voice();
        for command in state.voice.take_commands() {
            match command {
                VoiceCommand::Start => self.start(state),
                VoiceCommand::Stop => {
                    if let Some(runtime) = self.runtime.take() {
                        // Stopping can take up to two seconds while a model is loading.
                        let spawned = std::thread::Builder::new()
                            .name("slimllm-voice-stop".into())
                            .spawn(move || runtime.stop());
                        match spawned {
                            Ok(handle) => self.stopping.push(handle),
                            Err(error) => tracing::error!("voice stop thread: {error}"),
                        }
                    }
                    self.stopping.retain(|handle| !handle.is_finished());
                    self.events = None;
                }
                VoiceCommand::ChooseFolder => self.choose_folder(state),
                other => self.relay(other),
            }
        }
    }

    fn relay(&mut self, command: VoiceCommand) {
        let Some(runtime) = self.runtime.as_ref() else {
            return;
        };
        match command {
            VoiceCommand::SetListen(on) => runtime.set_listen(on),
            VoiceCommand::SetSpeak(on) => runtime.set_speak(on),
            VoiceCommand::SetVoice(name) => runtime.set_voice(VoiceId::new(name)),
            VoiceCommand::Delta { request, text } => runtime.speak_delta(request, &text),
            VoiceCommand::EndAnswer(request) => runtime.end_answer(request),
            VoiceCommand::StopSpeaking => runtime.stop_speaking(),
            VoiceCommand::SetSpeechPaused(paused) => runtime.set_speech_paused(paused),
            VoiceCommand::Pause(reason) => runtime.pause(reason),
            VoiceCommand::Resume(reason) => runtime.resume(reason),
            VoiceCommand::Start | VoiceCommand::Stop | VoiceCommand::ChooseFolder => {}
        }
    }

    /// Hands the runtime's events to the window; a heard sentence may become a request.
    pub fn poll(&mut self, state: &mut GuiState) -> Vec<Action> {
        self.poll_folder(state);
        let lips = self.runtime.as_ref().map(VoiceRuntime::lips);
        state.avatar_view.lips = lips.into_iter().flatten().map(cue).collect();
        let Some(events) = self.events.as_ref() else {
            return Vec::new();
        };
        let pending: Vec<VoiceEvent> = events.try_iter().collect();
        pending
            .into_iter()
            .filter_map(|event| state.on_voice_event(event))
            .collect()
    }

    /// Window close: stop the runtime (joins its workers) before anything else shuts down.
    pub fn shutdown(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.stop();
        }
        for handle in self.stopping.drain(..) {
            let _ = handle.join();
        }
        self.events = None;
    }
}

/// The avatar knows nothing of Voice, so each has its own.
fn cue(heard: slimllm_voice::lips::Cue) -> Cue {
    Cue {
        sound: heard.sound,
        start: heard.start,
        end: heard.end,
        loud: heard.loud,
    }
}

fn missing_hints(
    models_dir: &std::path::Path,
    places: &slimllm_core::models::places::Places,
    no_voices: bool,
) -> Vec<String> {
    let mut hints = Vec::new();
    match Manifest::built_in() {
        Ok(manifest) => {
            for (id, purpose) in NEEDED {
                let Some(spec) = manifest.model(id) else {
                    continue;
                };
                let folder = spec.model_dir(models_dir, places);
                let gone = spec
                    .files
                    .iter()
                    .any(|file| !folder.join(&file.path).is_file());
                if gone {
                    hints.push(format!(
                        "Missing files for {purpose}. Run scripts/fetch-voice-models.sh (folder {}).",
                        models_dir.display()
                    ));
                }
            }
        }
        Err(error) => hints.push(format!("Voice model list problem: {error}")),
    }
    if no_voices {
        hints.push("No voices found. Run `slimllm voice prepare <folder of .wav clips>`.".into());
    }
    hints
}

#[path = "voice_folder.rs"]
mod folder;

#[cfg(test)]
#[path = "voice_backend_tests.rs"]
mod tests;
