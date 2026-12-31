//! Microphone capture through CPAL: mono, resampled to 16 kHz, delivered as 512-sample frames.
//!
//! The audio callback only downmixes and queues (oldest samples dropped on overflow).
//! A worker thread resamples and cuts frames. When the microphone goes away or the system
//! picks another one (a headset plugged in or out), the capture moves to the current one by
//! itself; the listener only gets silence in between.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::SoundError;
use crate::current_device::{self, Held, Running, Side};
use crate::input_queue::InputQueue;
use crate::stream_resample::StreamResampler;

/// Output rate of the capture.
pub const CAPTURE_RATE: u32 = 16_000;
/// Samples per delivered frame (the VAD window).
pub const CAPTURE_FRAME: usize = 512;
/// Two seconds of device audio may wait for the worker before the oldest is dropped.
const QUEUE_SECONDS: usize = 2;

/// Names of the input devices CPAL can see.
pub fn input_device_names() -> Vec<String> {
    let host = cpal::default_host();
    match host.input_devices() {
        Ok(devices) => devices
            .map(|device| current_device::name(&device))
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "could not list audio input devices");
            Vec::new()
        }
    }
}

/// How often the stream is checked, and tried again while there is no microphone.
const CHECK: Duration = Duration::from_millis(100);
/// How often an open stream asks whether another microphone is the current one now.
const FOLLOW: Duration = Duration::from_secs(1);

pub struct MicCapture {
    stop: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
    control: Option<Sender<()>>,
    stream_thread: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
}

/// Device samples and their rate.
type Source = (Arc<InputQueue>, u32);
/// Opens and starts a stream: returns what keeps it alive and where its samples go. The flag
/// is set when the stream ends by itself.
type Opener = fn(&str, Arc<AtomicBool>) -> Result<(Box<dyn Held>, Source), SoundError>;

impl MicCapture {
    /// Opens the default input device when `device_name` is empty, or the exactly named one (the
    /// default one while that is not connected), and starts delivering frames to `on_frame`.
    /// `on_frame` returns `false` to stop the capture.
    pub fn start(
        device_name: &str,
        on_frame: impl FnMut(&[f32; CAPTURE_FRAME]) -> bool + Send + 'static,
    ) -> Result<Self, SoundError> {
        Self::with_opener(device_name, open_stream, on_frame)
    }

    fn with_opener(
        device_name: &str,
        opener: Opener,
        on_frame: impl FnMut(&[f32; CAPTURE_FRAME]) -> bool + Send + 'static,
    ) -> Result<Self, SoundError> {
        let name = device_name.to_owned();
        let lost = Arc::new(AtomicBool::new(false));
        let (control_tx, control_rx) = mpsc::channel();
        let (source_tx, source_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread_lost = lost.clone();
        let stream_thread = thread::Builder::new()
            .name("slimllm-cpal-input".into())
            .spawn(move || {
                run_input_thread(
                    &name,
                    opener,
                    &control_rx,
                    &source_tx,
                    &ready_tx,
                    &thread_lost,
                );
            })
            .map_err(|error| {
                SoundError::StreamConfig(format!("Could not start audio input: {error}"))
            })?;
        let opened = ready_rx.recv().unwrap_or_else(|error| {
            Err(SoundError::StreamConfig(format!(
                "Audio input did not finish opening: {error}"
            )))
        });
        let resampler =
            opened.and_then(|(queue, rate)| Ok((queue, StreamResampler::new(rate, CAPTURE_RATE)?)));
        let (queue, resampler) = match resampler {
            Ok(ready) => ready,
            Err(error) => {
                drop(control_tx);
                let _ = stream_thread.join();
                return Err(error);
            }
        };
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (stop, lost) = (stop.clone(), lost.clone());
            thread::Builder::new()
                .name("slimllm-mic-frames".into())
                .spawn(move || run_worker(queue, &source_rx, &stop, &lost, resampler, on_frame))
                .map_err(|error| {
                    SoundError::StreamConfig(format!(
                        "Could not start the microphone worker: {error}"
                    ))
                })?
        };
        Ok(Self {
            stop,
            lost,
            control: Some(control_tx),
            stream_thread: Some(stream_thread),
            worker: Some(worker),
        })
    }

    /// True while there is no microphone (unplugged, disabled, privacy switch); the capture
    /// carries on when there is one again.
    #[must_use]
    pub fn is_lost(&self) -> bool {
        self.lost.load(Ordering::SeqCst)
    }

    /// Stops the capture and releases the device. Safe to call twice.
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(control) = self.control.take() {
            let _ = control.send(());
        }
        for handle in [self.stream_thread.take(), self.worker.take()]
            .into_iter()
            .flatten()
        {
            if handle.join().is_err() {
                tracing::error!("audio input thread exited unexpectedly");
            }
        }
    }
}

impl Drop for MicCapture {
    fn drop(&mut self) {
        self.stop();
    }
}

fn run_worker(
    mut queue: Arc<InputQueue>,
    sources: &Receiver<Source>,
    stop: &AtomicBool,
    lost: &AtomicBool,
    mut resampler: StreamResampler,
    mut on_frame: impl FnMut(&[f32; CAPTURE_FRAME]) -> bool,
) {
    // One frame's worth of time.
    const WAIT: Duration = Duration::from_millis(CAPTURE_FRAME as u64 * 1000 / CAPTURE_RATE as u64);
    let mut ready: Vec<f32> = Vec::new();
    while !stop.load(Ordering::SeqCst) {
        while let Ok((next, rate)) = sources.try_recv() {
            match StreamResampler::new(rate, CAPTURE_RATE) {
                Ok(new) => (queue, resampler) = (next, new),
                Err(error) => {
                    tracing::error!(%error, "microphone resampling failed");
                    return;
                }
            }
            ready.clear();
        }
        let raw = queue.take(WAIT);
        if raw.is_empty() {
            // Silence while there is no microphone, so a sentence cut off by it still ends.
            if lost.load(Ordering::SeqCst) && !on_frame(&[0.0; CAPTURE_FRAME]) {
                return;
            }
            continue;
        }
        match resampler.process(&raw) {
            Ok(converted) => ready.extend(converted),
            Err(error) => {
                tracing::error!(%error, "microphone resampling failed");
                return;
            }
        }
        let (frames, rest) = ready.as_chunks::<CAPTURE_FRAME>();
        for frame in frames {
            if !on_frame(frame) {
                return;
            }
        }
        ready = rest.to_vec();
    }
}

fn run_input_thread(
    device_name: &str,
    opener: Opener,
    control: &Receiver<()>,
    sources: &Sender<Source>,
    ready: &mpsc::SyncSender<Result<Source, SoundError>>,
    lost: &Arc<AtomicBool>,
) {
    let mut stream = match opener(device_name, lost.clone()) {
        Ok((stream, source)) => {
            if ready.send(Ok(source)).is_err() {
                return;
            }
            Some(stream)
        }
        Err(error) => {
            let _ = ready.send(Err(error));
            return;
        }
    };
    let mut followed = Instant::now();
    while let Err(RecvTimeoutError::Timeout) = control.recv_timeout(CHECK) {
        if let Some(open) = &stream
            && !lost.load(Ordering::SeqCst)
        {
            if followed.elapsed() < FOLLOW {
                continue;
            }
            followed = Instant::now();
            if !open.moved() {
                continue;
            }
        }
        if stream.take().is_some() {
            tracing::warn!("the microphone changed; moving to the current one");
        }
        // The system may still be busy changing devices, or have no microphone for now.
        lost.store(false, Ordering::SeqCst);
        match opener(device_name, lost.clone()) {
            Ok((opened, source)) => {
                if sources.send(source).is_err() {
                    return;
                }
                stream = Some(opened);
            }
            Err(_) => lost.store(true, Ordering::SeqCst),
        }
    }
}

/// The real [`Opener`].
fn open_stream(
    device_name: &str,
    lost: Arc<AtomicBool>,
) -> Result<(Box<dyn Held>, Source), SoundError> {
    let host = cpal::default_host();
    let device = current_device::select(&host, Side::Input, device_name)
        .ok_or_else(|| SoundError::NoInputDevice("connect a microphone and try again".into()))?;
    let supported = device.default_input_config().map_err(|error| {
        SoundError::StreamConfig(format!(
            "Could not read the input device configuration: {error}"
        ))
    })?;
    let rate = supported.sample_rate();
    let channels = usize::from(supported.channels());
    if rate == 0 || channels == 0 {
        return Err(SoundError::StreamConfig(
            "The input device reported an empty audio configuration".into(),
        ));
    }
    let queue = Arc::new(InputQueue::new(rate as usize * QUEUE_SECONDS));
    let config = supported.config();
    macro_rules! build {
        ($t:ty) => {
            build_stream::<$t>(&device, config, channels, queue.clone(), lost)
        };
    }
    let stream = match supported.sample_format() {
        SampleFormat::F32 => build!(f32),
        SampleFormat::F64 => build!(f64),
        SampleFormat::I8 => build!(i8),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I32 => build!(i32),
        SampleFormat::I64 => build!(i64),
        SampleFormat::U8 => build!(u8),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U32 => build!(u32),
        SampleFormat::U64 => build!(u64),
        other => {
            return Err(SoundError::StreamConfig(format!(
                "The input device uses unsupported sample format '{other}'"
            )));
        }
    }
    .map_err(|error| {
        SoundError::StreamConfig(format!("Could not open the microphone stream: {error}"))
    })?;
    stream.play().map_err(|error| {
        SoundError::StreamConfig(format!("Could not start the audio input stream: {error}"))
    })?;
    let running = Running::new(stream, Side::Input, device_name, &device);
    Ok((Box::new(running), (queue, rate)))
}

fn build_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    queue: Arc<InputQueue>,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let scratch = Mutex::new(Vec::<f32>::new());
    device.build_input_stream::<T, _, _>(
        config,
        move |samples: &[T], _| {
            let mut mono = scratch
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            mono.clear();
            mono.extend(samples.chunks_exact(channels).map(|frame| {
                frame.iter().map(|s| f32::from_sample(*s)).sum::<f32>() / channels as f32
            }));
            queue.push(&mono);
        },
        move |error| {
            if crate::ends_stream(error.kind()) {
                tracing::warn!(%error, "audio input stream ended");
                lost.store(true, Ordering::SeqCst);
            }
        },
        None,
    )
}

#[cfg(test)]
#[path = "audio_in_tests.rs"]
mod tests;
