//! CPAL-backed playback with a bounded queue shared with the audio callback.

use std::any::Any;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, Sample, SampleFormat, SizedSample};

use crate::SoundError;
use crate::output_queue::SampleQueue;
pub use crate::output_stream::IDLE_CLOSE;
use crate::output_stream::{self, Control, Opener, Shared};
use crate::resample::resample_mono;

/// Mono f32 output. `play` queues samples and does not wait for playback to finish.
pub trait AudioOut: Send + Sync {
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<(), SoundError>;
    fn stop(&self);
    fn is_playing(&self) -> bool;
    /// Sound queued and not yet taken by the device, when the output can tell. The players
    /// use it to top the queue up before it runs dry; `None` makes them wait until it is empty.
    fn queued(&self) -> Option<Duration> {
        None
    }
}

/// The players top a known queue up once it holds less than this (15.5: waiting for an empty
/// queue left the device without sound for 10-20 ms every second when the PC was busy).
pub const REFILL_BELOW: Duration = Duration::from_millis(400);

/// True when a feeder should wait before pushing more: the output is still playing and holds
/// more than [`REFILL_BELOW`] (or anything at all when `drain` is set or it cannot tell).
pub(crate) fn should_wait(output: &dyn AudioOut, drain: bool) -> bool {
    if !output.is_playing() {
        return false;
    }
    match output.queued() {
        Some(queued) if !drain => queued > REFILL_BELOW,
        _ => true,
    }
}

/// Real output through the operating system's default or named CPAL device. The device
/// stream is open only while there is sound: it closes after [`IDLE_CLOSE`] of silence or a
/// device error, and the next `play` opens it again (on the current default device).
pub struct CpalOut {
    shared: Arc<Shared>,
    control: Sender<Control>,
    stream_thread: Mutex<Option<JoinHandle<()>>>,
}

impl CpalOut {
    /// Opens the default device when `device_name` is empty, or an exactly named output device.
    pub fn new(device_name: &str) -> Result<Self, SoundError> {
        Self::with_opener(device_name, open_stream, IDLE_CLOSE)
    }

    pub(crate) fn with_opener(
        device_name: &str,
        opener: Opener,
        idle_close: Duration,
    ) -> Result<Self, SoundError> {
        let selected_name = device_name.to_owned();
        let shared = Arc::new(Shared::new()?);
        let (control_tx, control_rx) = mpsc::channel();
        let thread_shared = shared.clone();
        let thread = thread::Builder::new()
            .name("slimllm-cpal-output".into())
            .spawn(move || {
                output_stream::run(
                    &selected_name,
                    opener,
                    idle_close,
                    &control_rx,
                    &thread_shared,
                );
            })
            .map_err(|error| {
                SoundError::StreamConfig(format!("Could not start audio output: {error}"))
            })?;
        let output = Self {
            shared,
            control: control_tx,
            stream_thread: Mutex::new(Some(thread)),
        };
        // Open now, so a missing device is reported here as before.
        output.ensure_open()?;
        Ok(output)
    }

    fn ensure_open(&self) -> Result<(), SoundError> {
        let (reply, answer) = mpsc::sync_channel(1);
        self.control
            .send(Control::Open(reply))
            .map_err(|_| SoundError::StreamConfig("the audio output has stopped".into()))?;
        answer.recv().map_err(|error| {
            SoundError::StreamConfig(format!("Audio output did not finish opening: {error}"))
        })?
    }

    /// Number of oldest samples discarded because the bounded queue was full.
    pub fn dropped_samples(&self) -> u64 {
        self.shared.state().queue.dropped_samples()
    }

    /// Holds the sound where it is, or lets it run again. Nothing queued is lost.
    pub fn set_paused(&self, paused: bool) {
        let mut state = self.shared.state();
        state.paused = paused;
        state.queue.set_paused(paused);
    }

    /// Sample rate selected by the device's default output configuration.
    pub fn device_sample_rate(&self) -> u32 {
        self.shared.state().rate
    }

    /// True while the device stream is open.
    pub fn is_open(&self) -> bool {
        self.shared.state().open
    }
}

impl AudioOut for CpalOut {
    fn play(&self, chunk: &[f32], sample_rate: u32) -> Result<(), SoundError> {
        if sample_rate == 0 {
            return Err(SoundError::InvalidInput(
                "sample rate must be greater than zero".into(),
            ));
        }
        if chunk.iter().any(|sample| !sample.is_finite()) {
            return Err(SoundError::InvalidInput(
                "samples must be finite numbers".into(),
            ));
        }
        // Twice at most: a stream closed between the check and the push is opened once more.
        for _ in 0..2 {
            {
                let mut state = self.shared.state();
                if state.open {
                    let converted = resample_mono(chunk, sample_rate, state.rate)?;
                    state.queue.push(&converted)?;
                    state.heard();
                    return Ok(());
                }
            }
            self.ensure_open()?;
        }
        Err(SoundError::StreamConfig(
            "the audio output closed while sound was arriving".into(),
        ))
    }

    fn stop(&self) {
        self.shared.state().queue.clear();
    }

    fn is_playing(&self) -> bool {
        let state = self.shared.state();
        state.open && state.queue.is_playing()
    }

    fn queued(&self) -> Option<Duration> {
        let state = self.shared.state();
        Some(Duration::from_secs_f64(
            state.queue.len() as f64 / f64::from(state.rate.max(1)),
        ))
    }
}

impl Drop for CpalOut {
    fn drop(&mut self) {
        let _ = self.control.send(Control::Shutdown);
        let thread = match self.stream_thread.lock() {
            Ok(mut stream_thread) => stream_thread.take(),
            Err(poisoned) => poisoned.into_inner().take(),
        };
        if let Some(thread) = thread {
            join_stream_thread(thread);
        }
    }
}

/// Returns the names of output devices currently visible to CPAL.
pub fn output_device_names() -> Vec<String> {
    let host = cpal::default_host();
    match host.output_devices() {
        Ok(devices) => devices
            .map(|device| match device.description() {
                Ok(description) => description.name().to_owned(),
                Err(_) => device.to_string(),
            })
            .collect(),
        Err(error) => {
            tracing::warn!(%error, "could not list audio output devices");
            Vec::new()
        }
    }
}

type Opened = (Box<dyn Any>, Arc<SampleQueue>, u32);

/// The real [`Opener`]: builds and starts a stream on the device.
fn open_stream(device_name: &str, lost: Arc<AtomicBool>) -> Result<Opened, SoundError> {
    let host = cpal::default_host();
    let device = select_device(&host, device_name)?;
    let supported = device.default_output_config().map_err(|error| {
        SoundError::StreamConfig(format!(
            "Could not read the output device configuration: {error}"
        ))
    })?;
    let rate = supported.sample_rate();
    let channels = usize::from(supported.channels());
    if rate == 0 || channels == 0 {
        return Err(SoundError::StreamConfig(
            "The output device reported an empty audio configuration".into(),
        ));
    }
    let config = supported.config();
    let queue = Arc::new(SampleQueue::new(rate)?);
    let sample_format = supported.sample_format();
    macro_rules! build {
        ($t:ty) => {
            build_stream::<$t>(&device, config, channels, queue.clone(), lost)
        };
    }
    let stream = match sample_format {
        SampleFormat::F32 => build!(f32),
        SampleFormat::F64 => build!(f64),
        SampleFormat::I8 => build!(i8),
        SampleFormat::I16 => build!(i16),
        SampleFormat::I24 => build!(cpal::I24),
        SampleFormat::I32 => build!(i32),
        SampleFormat::I64 => build!(i64),
        SampleFormat::U8 => build!(u8),
        SampleFormat::U16 => build!(u16),
        SampleFormat::U24 => build!(cpal::U24),
        SampleFormat::U32 => build!(u32),
        SampleFormat::U64 => build!(u64),
        other => {
            return Err(SoundError::StreamConfig(format!(
                "The output device uses unsupported sample format '{other}'"
            )));
        }
    }
    .map_err(|error| {
        SoundError::StreamConfig(format!("Could not open the audio stream: {error}"))
    })?;
    stream.play().map_err(|error| {
        SoundError::StreamConfig(format!("Could not start the audio stream: {error}"))
    })?;
    Ok((Box::new(stream), queue, rate))
}
fn select_device(host: &cpal::Host, device_name: &str) -> Result<cpal::Device, SoundError> {
    if device_name.is_empty() {
        return host.default_output_device().ok_or_else(|| {
            SoundError::NoOutputDevice("connect an audio output device and try again".into())
        });
    }

    let devices = host.output_devices().map_err(|error| {
        SoundError::StreamConfig(format!("Could not list output devices: {error}"))
    })?;
    for device in devices {
        if let Ok(description) = device.description()
            && description.name() == device_name
        {
            return Ok(device);
        }
    }
    Err(SoundError::NoOutputDevice(format!(
        "no output device is named '{device_name}'"
    )))
}

fn build_stream<T>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    channels: usize,
    queue: Arc<SampleQueue>,
    lost: Arc<AtomicBool>,
) -> Result<cpal::Stream, cpal::Error>
where
    T: SizedSample + FromSample<f32>,
{
    device.build_output_stream::<T, _, _>(
        config,
        move |samples: &mut [T], _| fill_output(samples, channels, &queue),
        move |error| {
            tracing::error!(%error, "audio output stream failed");
            lost.store(true, Ordering::SeqCst);
        },
        None,
    )
}

fn fill_output<T>(samples: &mut [T], channels: usize, queue: &SampleQueue)
where
    T: Sample + FromSample<f32>,
{
    if channels == 0 {
        return;
    }
    let complete_frames = samples.len() / channels;
    for frame in 0..complete_frames {
        let mono = queue.pop();
        let frame_start = frame * channels;
        for channel in 0..channels {
            samples[frame_start + channel] = T::from_sample(mono);
        }
    }
    for sample in &mut samples[complete_frames * channels..] {
        *sample = T::from_sample(0.0);
    }
}

fn join_stream_thread(thread: JoinHandle<()>) {
    if thread.join().is_err() {
        tracing::error!("audio output thread exited unexpectedly");
    }
}

#[cfg(test)]
#[path = "audio_out_tests.rs"]
mod tests;
