//! Microphone capture through CPAL: mono, resampled to 16 kHz, delivered as 512-sample frames.
//!
//! The audio callback only downmixes and queues (oldest samples dropped on overflow, counted).
//! A worker thread resamples and cuts frames. If the device disappears the worker ends and
//! drops the frame callback, so whoever listens notices instead of waiting forever; nothing here
//! panics because a microphone was unplugged.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::SoundError;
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
            .map(|device| match device.description() {
                Ok(description) => description.name().to_owned(),
                Err(_) => device.to_string(),
            })
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "could not list audio input devices");
            Vec::new()
        }
    }
}

pub struct MicCapture {
    queue: Arc<InputQueue>,
    stop: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
    control: Option<Sender<()>>,
    stream_thread: Option<JoinHandle<()>>,
    worker: Option<JoinHandle<()>>,
}

type Opened = (Arc<InputQueue>, u32, Arc<AtomicBool>);

impl MicCapture {
    /// Opens the default input device when `device_name` is empty, or the exactly named one, and
    /// starts delivering frames to `on_frame`. `on_frame` returns `false` to stop the capture.
    pub fn start(
        device_name: &str,
        on_frame: impl FnMut(&[f32; CAPTURE_FRAME]) -> bool + Send + 'static,
    ) -> Result<Self, SoundError> {
        let name = device_name.to_owned();
        let (control_tx, control_rx) = mpsc::channel();
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let stream_thread = thread::Builder::new()
            .name("slimllm-cpal-input".into())
            .spawn(move || run_input_thread(&name, control_rx, ready_tx))
            .map_err(|error| {
                SoundError::StreamConfig(format!("Could not start audio input: {error}"))
            })?;
        let opened: Result<Opened, SoundError> = match ready_rx.recv() {
            Ok(result) => result,
            Err(error) => Err(SoundError::StreamConfig(format!(
                "Audio input did not finish opening: {error}"
            ))),
        };
        let (queue, device_rate, lost) = match opened {
            Ok(opened) => opened,
            Err(error) => {
                let _ = stream_thread.join();
                return Err(error);
            }
        };
        let resampler = StreamResampler::new(device_rate, CAPTURE_RATE)?;
        let stop = Arc::new(AtomicBool::new(false));
        let worker = {
            let (queue, stop, lost) = (queue.clone(), stop.clone(), lost.clone());
            thread::Builder::new()
                .name("slimllm-mic-frames".into())
                .spawn(move || run_worker(&queue, &stop, &lost, resampler, on_frame))
                .map_err(|error| {
                    SoundError::StreamConfig(format!(
                        "Could not start the microphone worker: {error}"
                    ))
                })?
        };
        Ok(Self {
            queue,
            stop,
            lost,
            control: Some(control_tx),
            stream_thread: Some(stream_thread),
            worker: Some(worker),
        })
    }

    /// Device samples dropped because the worker could not keep up.
    #[must_use]
    pub fn dropped_samples(&self) -> u64 {
        self.queue.dropped_samples()
    }

    /// True once the device reported an error (unplugged, disabled, privacy switch).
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
    queue: &InputQueue,
    stop: &AtomicBool,
    lost: &AtomicBool,
    mut resampler: StreamResampler,
    mut on_frame: impl FnMut(&[f32; CAPTURE_FRAME]) -> bool,
) {
    let mut ready: Vec<f32> = Vec::new();
    while !stop.load(Ordering::SeqCst) && !lost.load(Ordering::SeqCst) {
        let raw = queue.take(Duration::from_millis(50));
        if raw.is_empty() {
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
    control: Receiver<()>,
    ready: mpsc::SyncSender<Result<Opened, SoundError>>,
) {
    match open_stream(device_name) {
        Ok((stream, opened)) => {
            if let Err(error) = stream.play() {
                let _ = ready.send(Err(SoundError::StreamConfig(format!(
                    "Could not start the audio input stream: {error}"
                ))));
                return;
            }
            if ready.send(Ok(opened)).is_err() {
                return;
            }
            let _ = control.recv();
            drop(stream);
        }
        Err(error) => {
            let _ = ready.send(Err(error));
        }
    }
}

fn select_device(host: &cpal::Host, device_name: &str) -> Result<cpal::Device, SoundError> {
    if device_name.is_empty() {
        return host
            .default_input_device()
            .ok_or_else(|| SoundError::NoInputDevice("connect a microphone and try again".into()));
    }
    let devices = host.input_devices().map_err(|error| {
        SoundError::StreamConfig(format!("Could not list input devices: {error}"))
    })?;
    for device in devices {
        if let Ok(description) = device.description()
            && description.name() == device_name
        {
            return Ok(device);
        }
    }
    Err(SoundError::NoInputDevice(format!(
        "no input device is named '{device_name}'"
    )))
}

fn open_stream(device_name: &str) -> Result<(cpal::Stream, Opened), SoundError> {
    let host = cpal::default_host();
    let device = select_device(&host, device_name)?;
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
    let lost = Arc::new(AtomicBool::new(false));
    let config = supported.config();
    macro_rules! build {
        ($t:ty) => {
            build_stream::<$t>(&device, config, channels, queue.clone(), lost.clone())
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
    Ok((stream, (queue, rate, lost)))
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
            tracing::error!(%error, "audio input stream failed");
            lost.store(true, Ordering::SeqCst);
        },
        None,
    )
}
