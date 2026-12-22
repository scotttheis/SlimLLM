//! The voice runtime (task 8.27, the design notes §3-4): one object the GUI creates when the
//! Voice switch goes on and drops when it goes off. It loads the engines in the background,
//! keeps Listen and Speak independent, coordinates the half-duplex gate, and reports state
//! through events. A load or device failure means `Error`, then `Off`, with a message: it never
//! panics the app. `stop()` (and `Drop`) joins every worker within two seconds.

use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

use slimllm_core::voice_config::VoiceConfig;

use crate::error::Result;
use crate::listen::ListenWorker;
use crate::settings::VoiceSettings;
use crate::speaker::{Speaker, SpeechKind};
use crate::state::Hub;
pub use crate::state::{PauseReason, VoiceEvent, VoiceState};
use crate::traits::{EngineFactory, VoiceId};

/// How long `stop()` waits for the workers before giving up (and logging it).
pub const STOP_DEADLINE: Duration = Duration::from_secs(2);

enum Command {
    Listen(bool),
    Speak(bool),
    Shutdown,
}

type SharedSpeaker = Arc<Mutex<Option<Arc<Speaker>>>>;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

pub struct VoiceRuntime {
    commands: Sender<Command>,
    hub: Arc<Hub>,
    speaker: SharedSpeaker,
    done: Option<mpsc::Receiver<()>>,
    control: Option<JoinHandle<()>>,
    voice: Arc<Mutex<VoiceId>>,
}

impl VoiceRuntime {
    /// Starts loading in the background (state `Loading`). `events` receives every change;
    /// `wake` is called after each event so a GUI can repaint.
    pub fn start(
        config: VoiceConfig,
        settings: VoiceSettings,
        factory: Arc<dyn EngineFactory>,
        events: Sender<VoiceEvent>,
        wake: Box<dyn Fn() + Send + Sync>,
    ) -> Self {
        let hub = Hub::new(events, wake);
        hub.update(|f| {
            f.off(false);
            f.loading(true);
        });
        let (commands, receiver) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let speaker: SharedSpeaker = Arc::new(Mutex::new(None));
        let voice = Arc::new(Mutex::new(VoiceId::new(settings.effective_voice(&config))));
        let control = Control {
            config,
            factory,
            hub: hub.clone(),
            speaker: speaker.clone(),
            voice: voice.clone(),
            listen: None,
            want_listen: settings.listen,
            want_speak: settings.speak,
        };
        let handle = std::thread::Builder::new()
            .name("slimllm-voice-control".into())
            .spawn(move || {
                control.run(receiver);
                let _ = done_tx.send(());
            })
            .ok();
        Self {
            commands,
            hub,
            speaker,
            done: Some(done_rx),
            control: handle,
            voice,
        }
    }

    #[must_use]
    pub fn state(&self) -> VoiceState {
        self.hub.state()
    }

    /// Listen on or off. Off closes the microphone and drops the VAD and recognizer, and an
    /// utterance being heard or recognized is discarded.
    pub fn set_listen(&self, on: bool) {
        let _ = self.commands.send(Command::Listen(on));
    }

    /// Speak on or off. Off silences the speakers and drops the speaking engine.
    pub fn set_speak(&self, on: bool) {
        let _ = self.commands.send(Command::Speak(on));
    }

    pub fn set_voice(&self, voice: VoiceId) {
        *lock(&self.voice) = voice.clone();
        if let Some(speaker) = self.current_speaker() {
            speaker.set_voice(voice);
        }
    }

    fn current_speaker(&self) -> Option<Arc<Speaker>> {
        lock(&self.speaker).clone()
    }

    /// More text of the assistant's answer `request_id`. Never pass tool text, resources or
    /// server prompts here.
    pub fn speak_delta(&self, request_id: u64, text: &str) {
        if let Some(speaker) = self.current_speaker() {
            speaker.speak_delta(request_id, SpeechKind::Assistant, text);
        }
    }

    pub fn end_answer(&self, request_id: u64) {
        if let Some(speaker) = self.current_speaker() {
            speaker.end_answer(request_id);
        }
    }

    /// Pause or carry on with the speech.
    pub fn set_speech_paused(&self, paused: bool) {
        if let Some(speaker) = self.current_speaker() {
            speaker.set_paused(paused);
        }
    }

    /// Esc/Stop: silence now and drop the rest of the answer.
    pub fn stop_speaking(&self) {
        if let Some(speaker) = self.current_speaker() {
            speaker.stop();
        }
    }

    pub fn pause(&self, reason: PauseReason) {
        self.hub.update(|f| f.pause(reason, true));
    }

    pub fn resume(&self, reason: PauseReason) {
        self.hub.update(|f| f.pause(reason, false));
    }

    /// Stops everything and joins the workers (at most [`STOP_DEADLINE`]).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let _ = self.commands.send(Command::Shutdown);
        if let Some(speaker) = self.current_speaker() {
            speaker.stop();
        }
        if let Some(done) = self.done.take() {
            match done.recv_timeout(STOP_DEADLINE) {
                Ok(()) | Err(RecvTimeoutError::Disconnected) => {
                    if let Some(handle) = self.control.take() {
                        let _ = handle.join();
                    }
                }
                Err(RecvTimeoutError::Timeout) => {
                    tracing::error!("the voice workers did not stop within 2 s; letting go");
                    self.control.take();
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn live_threads(&self) -> usize {
        self.hub
            .live_threads
            .load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl Drop for VoiceRuntime {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Control {
    config: VoiceConfig,
    factory: Arc<dyn EngineFactory>,
    hub: Arc<Hub>,
    speaker: SharedSpeaker,
    voice: Arc<Mutex<VoiceId>>,
    listen: Option<ListenWorker>,
    want_listen: bool,
    want_speak: bool,
}

impl Control {
    fn run(mut self, commands: mpsc::Receiver<Command>) {
        let _guard = self.hub.thread_guard();
        if let Err(error) = self.apply() {
            self.fail(error.to_string());
            return;
        }
        self.hub.update(|f| f.loading(false));
        loop {
            match commands.recv_timeout(Duration::from_millis(40)) {
                Ok(Command::Shutdown) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(Command::Listen(on)) => self.want_listen = on,
                Ok(Command::Speak(on)) => self.want_speak = on,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if let Err(error) = self.apply() {
                self.fail(error.to_string());
                return;
            }
            if self.listen.as_ref().is_some_and(ListenWorker::is_lost) {
                self.fail("The microphone stopped working (device lost?).".into());
                return;
            }
            let busy = lock(&self.speaker).as_ref().is_some_and(|s| s.is_busy());
            self.hub.update(|f| f.speaking(busy));
            let spoken_error = lock(&self.speaker).as_ref().and_then(|s| s.take_error());
            if let Some(message) = spoken_error {
                self.hub.send(VoiceEvent::Error(message));
            }
        }
        self.teardown();
        self.hub.update(|f| {
            f.listen(false);
            f.speaking(false);
            f.off(true);
        });
    }

    /// Brings the loaded engines in line with the Listen and Speak switches.
    fn apply(&mut self) -> Result<()> {
        let speaking_now = lock(&self.speaker).is_some();
        if self.want_speak && !speaking_now {
            self.hub.update(|f| f.loading(true));
            let tts = self.factory.tts(&self.config)?;
            let out = self.factory.audio_out(&self.config)?;
            let voice = lock(&self.voice).clone();
            let speaker = Speaker::start(tts, out, voice, self.config.max_speak_chars);
            *lock(&self.speaker) = Some(Arc::new(speaker));
            self.hub.update(|f| f.loading(false));
        } else if !self.want_speak && speaking_now {
            let old = lock(&self.speaker).take();
            if let Some(speaker) = old {
                speaker.stop();
            }
            self.hub.update(|f| f.speaking(false));
        }
        if self.want_listen && self.listen.is_none() {
            self.hub.update(|f| f.loading(true));
            let input = self.factory.audio_in(&self.config)?;
            let vad = self.factory.vad(&self.config)?;
            let stt = self.factory.stt(&self.config)?;
            let speaker = self.speaker.clone();
            let busy: Arc<dyn Fn() -> bool + Send + Sync> =
                Arc::new(move || lock(&speaker).as_ref().is_some_and(|s| s.is_busy()));
            let worker =
                ListenWorker::start(input, vad, stt, &self.config, self.hub.clone(), busy)?;
            self.listen = Some(worker);
            self.hub.update(|f| {
                f.loading(false);
                f.listen(true);
            });
        } else if !self.want_listen && self.listen.is_some() {
            self.listen = None; // drop stops and joins it
            self.hub.update(|f| f.listen(false));
        } else if self.want_listen {
            self.hub.update(|f| f.listen(true));
        }
        Ok(())
    }

    fn fail(&mut self, message: String) {
        tracing::error!(%message, "voice failed to load");
        self.teardown();
        self.hub.update(|f| {
            f.loading(false);
            f.error(Some(message.clone()));
        });
        self.hub.send(VoiceEvent::Error(message));
        self.hub.update(|f| {
            f.error(None);
            f.listen(false);
            f.speaking(false);
            f.off(true);
        });
    }

    fn teardown(&mut self) {
        self.listen = None;
        let old = lock(&self.speaker).take();
        drop(old);
    }
}

#[cfg(test)]
#[path = "runtime_tests.rs"]
mod tests;
