use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender};
use std::time::{Duration, Instant};

use super::*;
use crate::error::VoiceError;
use crate::fakes::{FakeFactory, FakeOut};
use crate::traits::{AudioIn, AudioOut, Cancel, FRAME_SAMPLES, Stt, Tts, Vad};

type Frame = [f32; FRAME_SAMPLES];

#[derive(Default)]
struct Probe {
    created: AtomicUsize,
    dropped: AtomicUsize,
}

struct Counted<T> {
    inner: T,
    probe: Arc<Probe>,
}

impl<T> Counted<T> {
    fn new(inner: T, probe: &Arc<Probe>) -> Self {
        probe.created.fetch_add(1, Ordering::SeqCst);
        Self {
            inner,
            probe: probe.clone(),
        }
    }
}

impl<T> Drop for Counted<T> {
    fn drop(&mut self) {
        self.probe.dropped.fetch_add(1, Ordering::SeqCst);
    }
}

/// A microphone the test feeds by hand through `feed`.
#[derive(Clone, Default)]
struct Mic {
    sender: Arc<Mutex<Option<SyncSender<Frame>>>>,
}

impl Mic {
    fn feed(&self, frames: impl IntoIterator<Item = Frame>) {
        let sender = lock(&self.sender).clone().expect("microphone not started");
        for frame in frames {
            sender.send(frame).unwrap();
        }
    }
}

struct MicIn(Mic);

impl AudioIn for MicIn {
    fn start(&mut self, frames: SyncSender<Frame>) -> Result<()> {
        *lock(&self.0.sender) = Some(frames);
        Ok(())
    }
    fn stop(&mut self) {
        lock(&self.0.sender).take();
    }
}

/// Frames filled with 0.9 count as speech, frames of 0.0 as silence.
struct ToneVad;

impl Vad for ToneVad {
    fn speech_prob(&mut self, frame: &Frame) -> f32 {
        if frame[0] > 0.5 { 0.95 } else { 0.0 }
    }
    fn reset(&mut self) {}
}

struct SlowStt {
    delay: Duration,
}

impl Stt for SlowStt {
    fn transcribe(&mut self, _pcm: &[f32], _cancel: &Cancel) -> Result<String> {
        std::thread::sleep(self.delay);
        Ok("hello there friend".to_string())
    }
}

/// Speaks `chunks` chunks, each taking `pause_ms`.
struct SlowTts {
    chunks: usize,
    pause_ms: u64,
}

impl Tts for SlowTts {
    fn sample_rate(&self) -> u32 {
        24_000
    }
    fn synthesize(
        &mut self,
        _text: &str,
        _voice: &VoiceId,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<()> {
        for _ in 0..self.chunks {
            if cancel.is_set() {
                break;
            }
            std::thread::sleep(Duration::from_millis(self.pause_ms));
            sink(&[0.1; 240]);
        }
        Ok(())
    }
}

struct TestFactory {
    probe: Arc<Probe>,
    mic: Mic,
    out: Arc<FakeOut>,
    fail: Option<&'static str>,
    stt_delay: Duration,
    tts_chunks: usize,
}

impl TestFactory {
    fn new() -> Self {
        Self {
            probe: Arc::new(Probe::default()),
            mic: Mic::default(),
            out: FakeOut::new(),
            fail: None,
            stt_delay: Duration::ZERO,
            tts_chunks: 2,
        }
    }
    fn check(&self, what: &'static str) -> Result<()> {
        match self.fail {
            Some(f) if f == what => Err(VoiceError::Model(format!("fake {what} failed"))),
            _ => Ok(()),
        }
    }
}

struct CountedIn(Counted<MicIn>);
impl AudioIn for CountedIn {
    fn start(&mut self, frames: SyncSender<Frame>) -> Result<()> {
        self.0.inner.start(frames)
    }
    fn stop(&mut self) {
        self.0.inner.stop();
    }
}
struct CountedVad(Counted<ToneVad>);
impl Vad for CountedVad {
    fn speech_prob(&mut self, frame: &Frame) -> f32 {
        self.0.inner.speech_prob(frame)
    }
    fn reset(&mut self) {}
}
struct CountedStt(Counted<SlowStt>);
impl Stt for CountedStt {
    fn transcribe(&mut self, pcm: &[f32], cancel: &Cancel) -> Result<String> {
        self.0.inner.transcribe(pcm, cancel)
    }
}
struct CountedTts(Counted<SlowTts>);
impl Tts for CountedTts {
    fn sample_rate(&self) -> u32 {
        24_000
    }
    fn synthesize(
        &mut self,
        text: &str,
        voice: &VoiceId,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<()> {
        self.0.inner.synthesize(text, voice, cancel, sink)
    }
}

impl EngineFactory for TestFactory {
    fn audio_in(&self, _: &VoiceConfig) -> Result<Box<dyn AudioIn>> {
        self.check("audio_in")?;
        Ok(Box::new(CountedIn(Counted::new(
            MicIn(self.mic.clone()),
            &self.probe,
        ))))
    }
    fn audio_out(&self, _: &VoiceConfig) -> Result<Arc<dyn AudioOut>> {
        self.check("audio_out")?;
        Ok(self.out.clone() as Arc<dyn AudioOut>)
    }
    fn vad(&self, _: &VoiceConfig) -> Result<Box<dyn Vad>> {
        self.check("vad")?;
        Ok(Box::new(CountedVad(Counted::new(ToneVad, &self.probe))))
    }
    fn stt(&self, _: &VoiceConfig) -> Result<Box<dyn Stt>> {
        self.check("stt")?;
        let stt = SlowStt {
            delay: self.stt_delay,
        };
        Ok(Box::new(CountedStt(Counted::new(stt, &self.probe))))
    }
    fn tts(&self, _: &VoiceConfig) -> Result<Box<dyn Tts>> {
        self.check("tts")?;
        let tts = SlowTts {
            chunks: self.tts_chunks,
            pause_ms: 40,
        };
        Ok(Box::new(CountedTts(Counted::new(tts, &self.probe))))
    }
}

fn config() -> VoiceConfig {
    VoiceConfig {
        silence_ms: 200,
        min_speech_ms: 100,
        resume_after_ms: 100,
        // A fake microphone that ends is not a lost device.
        input_device: "file:fake.wav".into(),
        ..VoiceConfig::default()
    }
}

fn settings(listen: bool, speak: bool) -> VoiceSettings {
    VoiceSettings {
        on: true,
        listen,
        speak,
        voice: String::new(),
        auto_send: true,
    }
}

fn start(
    factory: &Arc<TestFactory>,
    listen: bool,
    speak: bool,
) -> (VoiceRuntime, Receiver<VoiceEvent>) {
    let (tx, rx) = mpsc::channel();
    let factory: Arc<dyn EngineFactory> = factory.clone();
    let runtime = VoiceRuntime::start(
        config(),
        settings(listen, speak),
        factory,
        tx,
        Box::new(|| {}),
    );
    (runtime, rx)
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "timed out: {what}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn wait_state(runtime: &VoiceRuntime, wanted: VoiceState) {
    until(&format!("state {wanted:?}"), || runtime.state() == wanted);
}

fn drain(rx: &Receiver<VoiceEvent>) -> Vec<VoiceEvent> {
    rx.try_iter().collect()
}

fn speech(frames: usize) -> Vec<Frame> {
    vec![[0.9; FRAME_SAMPLES]; frames]
}
fn quiet(frames: usize) -> Vec<Frame> {
    vec![[0.0; FRAME_SAMPLES]; frames]
}
fn utterance() -> Vec<Frame> {
    [speech(10), quiet(10)].concat()
}

#[test]
fn on_leads_to_ready_or_listening() {
    let factory = Arc::new(TestFactory::new());
    let (runtime, _rx) = start(&factory, false, true);
    wait_state(&runtime, VoiceState::Ready);
    drop(runtime);
    let (runtime, _rx) = start(&factory, true, true);
    wait_state(&runtime, VoiceState::Listening);
}

#[test]
fn a_spoken_utterance_becomes_a_transcript_and_the_mic_level_is_reported() {
    let factory = Arc::new(TestFactory::new());
    let (runtime, rx) = start(&factory, true, false);
    wait_state(&runtime, VoiceState::Listening);
    factory.mic.feed(utterance());
    until("a transcript", || {
        drain(&rx)
            .iter()
            .any(|e| *e == VoiceEvent::Transcript("hello there friend".into()))
    });
    wait_state(&runtime, VoiceState::Listening);
    let _ = runtime;
}

/// 15.5: every third frame sent a level, so a quiet room woke the window 10 times a second.
#[test]
fn a_steady_quiet_mic_sends_its_level_once_and_a_change_is_sent() {
    let levels = |events: &[VoiceEvent]| {
        events
            .iter()
            .filter_map(|e| match e {
                VoiceEvent::MicLevel(level) => Some(*level),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let factory = Arc::new(TestFactory::new());
    let (runtime, rx) = start(&factory, true, false);
    wait_state(&runtime, VoiceState::Listening);
    factory.mic.feed(quiet(60));
    factory.mic.feed(speech(3));
    let mut seen = Vec::new();
    until("the loud frames' level", || {
        seen.extend(levels(&drain(&rx)));
        seen.iter().any(|level| *level > 0.5)
    });
    let quiet_readings = seen.iter().filter(|level| **level == 0.0).count();
    assert_eq!(quiet_readings, 1, "levels sent: {seen:?}");
    let _ = runtime;
}

#[test]
fn off_joins_every_worker_and_frees_every_engine() {
    let factory = Arc::new(TestFactory::new());
    let (mut runtime, _rx) = start(&factory, true, true);
    wait_state(&runtime, VoiceState::Listening);
    assert!(runtime.live_threads() >= 2, "control and listening threads");
    runtime.shutdown();
    assert_eq!(runtime.live_threads(), 0);
    assert_eq!(runtime.state(), VoiceState::Off);
    assert_eq!(
        factory.probe.created.load(Ordering::SeqCst),
        factory.probe.dropped.load(Ordering::SeqCst),
        "every engine was dropped"
    );
    assert!(factory.probe.created.load(Ordering::SeqCst) >= 4);
}

#[test]
fn listen_off_discards_the_utterance_being_recognized() {
    let mut factory = TestFactory::new();
    factory.stt_delay = Duration::from_millis(400);
    let factory = Arc::new(factory);
    let (runtime, rx) = start(&factory, true, false);
    wait_state(&runtime, VoiceState::Listening);
    factory.mic.feed(utterance());
    wait_state(&runtime, VoiceState::Transcribing);
    runtime.set_listen(false);
    wait_state(&runtime, VoiceState::Ready);
    std::thread::sleep(Duration::from_millis(600));
    assert!(
        !drain(&rx)
            .iter()
            .any(|e| matches!(e, VoiceEvent::Transcript(_))),
        "a discarded utterance must not be delivered"
    );
}

#[test]
fn speak_off_silences_the_speakers_and_drops_the_engine() {
    let mut factory = TestFactory::new();
    factory.tts_chunks = 100;
    let factory = Arc::new(factory);
    let (runtime, _rx) = start(&factory, false, true);
    wait_state(&runtime, VoiceState::Ready);
    runtime.speak_delta(1, "This is a long sentence that takes a while to say.");
    runtime.end_answer(1);
    wait_state(&runtime, VoiceState::Speaking);
    runtime.set_speak(false);
    wait_state(&runtime, VoiceState::Ready);
    assert!(factory.out.played().is_empty());
    assert!(!factory.out.is_playing());
    until("the speaking engine is dropped", || {
        factory.probe.created.load(Ordering::SeqCst) == factory.probe.dropped.load(Ordering::SeqCst)
    });
    runtime.speak_delta(2, "Ignored because Speak is off.");
    std::thread::sleep(Duration::from_millis(100));
    assert!(factory.out.played().is_empty());
}

#[test]
fn a_load_failure_goes_to_error_then_off_without_a_panic() {
    for broken in ["tts", "audio_out", "audio_in", "vad", "stt"] {
        let mut factory = TestFactory::new();
        factory.fail = Some(broken);
        let factory = Arc::new(factory);
        let (runtime, rx) = start(&factory, true, true);
        wait_state(&runtime, VoiceState::Off);
        let events = drain(&rx);
        let error_at = events
            .iter()
            .position(
                |e| matches!(e, VoiceEvent::State(VoiceState::Error(m)) if m.contains(broken)),
            )
            .unwrap_or_else(|| panic!("{broken}: no error state in {events:?}"));
        let off_at = events
            .iter()
            .rposition(|e| *e == VoiceEvent::State(VoiceState::Off))
            .unwrap();
        assert!(error_at < off_at, "{broken}: {events:?}");
        assert!(
            events
                .iter()
                .any(|e| matches!(e, VoiceEvent::Error(m) if m.contains(broken)))
        );
        assert_eq!(
            factory.probe.created.load(Ordering::SeqCst),
            factory.probe.dropped.load(Ordering::SeqCst),
            "{broken}: engines leaked"
        );
    }
}

#[test]
fn the_mic_is_gated_while_speaking_and_reopens_after() {
    let mut factory = TestFactory::new();
    factory.tts_chunks = 60; // about 2.4 s of speech per sentence
    let factory = Arc::new(factory);
    let (runtime, rx) = start(&factory, true, true);
    wait_state(&runtime, VoiceState::Listening);
    runtime.speak_delta(1, "This sentence is long enough to be spoken for a while.");
    runtime.end_answer(1);
    wait_state(&runtime, VoiceState::Speaking);
    factory.mic.feed(utterance());
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        !drain(&rx)
            .iter()
            .any(|e| matches!(e, VoiceEvent::Transcript(_))),
        "heard itself while speaking"
    );
    runtime.stop_speaking();
    wait_state(&runtime, VoiceState::Listening);
    // Real frames keep arriving every 32 ms, which is what lets the gate notice the quiet.
    for _ in 0..12 {
        factory.mic.feed(quiet(1));
        std::thread::sleep(Duration::from_millis(32));
    }
    factory.mic.feed(utterance());
    until("a transcript after the gate reopened", || {
        drain(&rx)
            .iter()
            .any(|e| matches!(e, VoiceEvent::Transcript(_)))
    });
}

#[test]
fn pausing_holds_listening_back_and_resuming_restores_it() {
    let factory = Arc::new(TestFactory::new());
    let (runtime, rx) = start(&factory, true, false);
    wait_state(&runtime, VoiceState::Listening);
    runtime.pause(PauseReason::Typing);
    wait_state(&runtime, VoiceState::Paused);
    factory.mic.feed(utterance());
    std::thread::sleep(Duration::from_millis(300));
    assert!(
        !drain(&rx)
            .iter()
            .any(|e| matches!(e, VoiceEvent::Transcript(_)))
    );
    runtime.pause(PauseReason::Dialog);
    runtime.resume(PauseReason::Typing);
    assert_eq!(
        runtime.state(),
        VoiceState::Paused,
        "one reason is still active"
    );
    runtime.resume(PauseReason::Dialog);
    wait_state(&runtime, VoiceState::Listening);
}

#[test]
fn a_lost_microphone_is_an_error_then_off() {
    let factory = Arc::new(TestFactory::new());
    let (tx, rx) = mpsc::channel();
    let mut cfg = config();
    cfg.input_device = String::new(); // a real device: its end means it was lost
    let dyn_factory: Arc<dyn EngineFactory> = factory.clone();
    let runtime = VoiceRuntime::start(cfg, settings(true, false), dyn_factory, tx, Box::new(|| {}));
    wait_state(&runtime, VoiceState::Listening);
    // The device goes away: its sender is dropped.
    lock(&factory.mic.sender).take();
    wait_state(&runtime, VoiceState::Off);
    assert!(
        drain(&rx)
            .iter()
            .any(|e| matches!(e, VoiceEvent::State(VoiceState::Error(_))))
    );
}

#[test]
fn twenty_on_off_cycles_leave_no_threads_or_engines_behind() {
    let factory = Arc::new(TestFactory::new());
    for _ in 0..20 {
        let (mut runtime, _rx) = start(&factory, true, true);
        wait_state(&runtime, VoiceState::Listening);
        runtime.shutdown();
        assert_eq!(runtime.live_threads(), 0);
    }
    assert_eq!(
        factory.probe.created.load(Ordering::SeqCst),
        factory.probe.dropped.load(Ordering::SeqCst)
    );
    let _ = FakeFactory::new();
}
