//! The listening worker: microphone frames in, finished utterances out (task 8.27). One thread
//! owns the microphone, the VAD and the recognizer. It drops frames while the speakers talk (the
//! half-duplex gate) and while the app is busy (paused), and it throws away any half-heard
//! utterance when that happens or when Listen is switched off.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{RecvTimeoutError, sync_channel};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use slimllm_core::voice_config::VoiceConfig;

use crate::error::{Result, VoiceError};
use crate::gate::{Admission, MicGate};
use crate::segmenter::{SegmentEvent, Segmenter, SegmenterSettings};
use crate::state::{Hub, VoiceEvent};
use crate::stt::enough_words;
use crate::traits::{AudioIn, Cancel, FRAME_SAMPLES, Stt, Vad};

/// How often a loudness reading is sent (every this many frames, 96 ms).
const LEVEL_EVERY: usize = 3;
/// A reading is sent only when it moved by at least this much (1% of the level bar).
const LEVEL_STEP: f32 = 0.01;

pub(crate) struct ListenWorker {
    stop: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
    cancel: Cancel,
    handle: Option<JoinHandle<()>>,
}

fn level(frame: &[f32; FRAME_SAMPLES]) -> f32 {
    let mean_square = frame.iter().map(|s| s * s).sum::<f32>() / FRAME_SAMPLES as f32;
    (mean_square.sqrt() * 4.0).min(1.0)
}

impl ListenWorker {
    /// Starts the microphone and the worker. A microphone that cannot start is an error here.
    pub(crate) fn start(
        mut input: Box<dyn AudioIn>,
        vad: Box<dyn Vad>,
        stt: Box<dyn Stt>,
        config: &VoiceConfig,
        hub: Arc<Hub>,
        speaking: Arc<dyn Fn() -> bool + Send + Sync>,
    ) -> Result<Self> {
        let (tx, rx) = sync_channel::<[f32; FRAME_SAMPLES]>(256);
        input.start(tx)?;
        let stop = Arc::new(AtomicBool::new(false));
        let cancel = Cancel::new();
        let settings = SegmenterSettings::from_config(config);
        let resume_after_ms = config.resume_after_ms;
        let from_file = config.input_file().is_some();
        let lost = Arc::new(AtomicBool::new(false));
        let (worker_stop, worker_cancel, worker_lost) =
            (stop.clone(), cancel.clone(), lost.clone());
        // Counted before the thread starts: it can report "Listening" before it runs far.
        let guard = hub.thread_guard();
        let handle = std::thread::Builder::new()
            .name("slimllm-voice-listen".into())
            .spawn(move || {
                let _guard = guard;
                let mut vad = vad;
                let mut stt = stt;
                let mut segmenter = Segmenter::new(settings);
                let mut gate = MicGate::new(resume_after_ms);
                let clock = Instant::now();
                let mut counter = 0usize;
                let mut held_back = false;
                let mut last_level = f32::NEG_INFINITY;
                let finish = |event: Option<SegmentEvent>, stt: &mut Box<dyn Stt>| match event {
                    Some(SegmentEvent::Started) => hub.update(|f| f.hearing(true)),
                    Some(SegmentEvent::TooShort) => hub.update(|f| f.hearing(false)),
                    Some(SegmentEvent::Finished(pcm)) => {
                        hub.update(|f| {
                            f.hearing(false);
                            f.transcribing(true);
                        });
                        let heard = stt.transcribe(&pcm, &worker_cancel);
                        hub.update(|f| f.transcribing(false));
                        match heard {
                            Ok(text)
                                if !worker_stop.load(Ordering::SeqCst) && enough_words(&text) =>
                            {
                                hub.send(VoiceEvent::Transcript(text));
                            }
                            Ok(_) => {}
                            Err(error) => hub.send(VoiceEvent::Error(error.to_string())),
                        }
                    }
                    None => {}
                };
                while !worker_stop.load(Ordering::SeqCst) {
                    let frame = match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(frame) => frame,
                        Err(RecvTimeoutError::Timeout) => continue,
                        Err(RecvTimeoutError::Disconnected) => {
                            finish(segmenter.flush(), &mut stt);
                            if !from_file && !worker_stop.load(Ordering::SeqCst) {
                                worker_lost.store(true, Ordering::SeqCst);
                            }
                            break;
                        }
                    };
                    let now = clock.elapsed().as_millis() as u64;
                    if speaking() {
                        gate.begin_speaking();
                    } else {
                        gate.end_speaking(now);
                    }
                    let admission = gate.admit(now);
                    if admission == Admission::Drop || hub.is_paused() {
                        if !held_back {
                            held_back = true;
                            segmenter.reset(&mut *vad);
                            hub.update(|f| f.hearing(false));
                        }
                        continue;
                    }
                    if admission == Admission::Reopened || held_back {
                        held_back = false;
                        segmenter.reset(&mut *vad);
                    }
                    counter += 1;
                    if counter.is_multiple_of(LEVEL_EVERY) {
                        // Only a visible change: every reading wakes the window, and in a
                        // quiet room that was 10 redraws a second of an unchanged bar (15.5).
                        let now_level = level(&frame);
                        if (now_level - last_level).abs() >= LEVEL_STEP {
                            last_level = now_level;
                            hub.send(VoiceEvent::MicLevel(now_level));
                        }
                    }
                    finish(segmenter.feed(&frame, &mut *vad), &mut stt);
                }
                drop(rx);
                input.stop();
            })
            .map_err(|error| VoiceError::Device(format!("cannot start listening: {error}")))?;
        Ok(Self {
            stop,
            lost,
            cancel,
            handle: Some(handle),
        })
    }

    /// True when the microphone stopped by itself (device lost); the runtime then reports an error.
    pub(crate) fn is_lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    /// Stops listening: an utterance being recognized is abandoned, and the thread is joined.
    pub(crate) fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        self.cancel.set();
        if let Some(handle) = self.handle.take()
            && handle.join().is_err()
        {
            tracing::error!("the listening thread ended unexpectedly");
        }
    }
}

impl Drop for ListenWorker {
    fn drop(&mut self) {
        self.stop();
    }
}
