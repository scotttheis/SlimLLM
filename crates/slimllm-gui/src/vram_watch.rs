//! The status bar's VRAM readout: how much GPU memory Chat's engine (llama-server and the
//! model processes it starts) and Audio's models (loaded inside this app) hold. A background
//! thread reads the numbers every few seconds; the window only shows the latest reading.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use slimllm_core::gpu_memory::{GpuMemory, size_text};
use slimllm_core::paths::AppPaths;

const EVERY: Duration = Duration::from_secs(3);

/// One reading, in MiB.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VramSample {
    /// The engine and its model processes; `None` when the engine is not running.
    pub chat_mb: Option<u32>,
    /// This app's own process: the window's drawing plus any Audio model.
    pub app_mb: u32,
}

/// The latest reading and what the app used before Audio loaded anything.
#[derive(Default)]
pub struct VramWatch {
    latest: Option<Arc<Mutex<Option<VramSample>>>>,
    /// The app's own use with no Audio model loaded (the window's drawing), so Audio's share
    /// is what it adds on top.
    baseline_mb: Option<u32>,
}

impl VramWatch {
    /// Starts reading in the background; `wake` repaints the window when a number changes.
    pub fn start(paths: AppPaths, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        let latest = Arc::new(Mutex::new(None));
        let slot = Arc::downgrade(&latest);
        let spawned = std::thread::Builder::new()
            .name("vram-watch".into())
            .spawn(move || {
                // Stops by itself once the window (the only other owner) is gone.
                while let Some(slot) = slot.upgrade() {
                    let sample = GpuMemory::read().map(|gpu| sample_of(&gpu, &paths));
                    let changed = slot.lock().is_ok_and(|mut held| {
                        let changed = *held != sample;
                        *held = sample;
                        changed
                    });
                    drop(slot);
                    if changed {
                        wake();
                    }
                    std::thread::sleep(EVERY);
                }
            });
        Self {
            latest: spawned.is_ok().then_some(latest),
            baseline_mb: None,
        }
    }

    /// A fixed reading (screenshots and tests).
    #[must_use]
    pub fn fixed(sample: VramSample, baseline_mb: Option<u32>) -> Self {
        Self {
            latest: Some(Arc::new(Mutex::new(Some(sample)))),
            baseline_mb,
        }
    }

    #[must_use]
    pub fn latest(&self) -> Option<VramSample> {
        self.latest.as_ref()?.lock().ok().and_then(|held| *held)
    }

    /// The status bar text, or `None` while there is no reading. `audio_idle`: no Audio model
    /// is loaded or loading, so the app's own use now is its baseline.
    pub fn text(&mut self, audio_loaded: bool, audio_idle: bool) -> Option<String> {
        let sample = self.latest()?;
        if audio_idle {
            self.baseline_mb = Some(sample.app_mb);
        }
        Some(status_text(sample, audio_loaded, self.baseline_mb))
    }
}

fn sample_of(gpu: &GpuMemory, paths: &AppPaths) -> VramSample {
    let engine = slimllm_core::engine::state::read_state(paths)
        .and_then(|state| state.engine_pid)
        // A recorded PID that now belongs to some other program is not our engine.
        .filter(|&pid| gpu.name(pid).is_some_and(|name| name.starts_with("llama")));
    VramSample {
        chat_mb: engine.map(|pid| gpu.tree_mb(pid)),
        app_mb: gpu.process_mb(std::process::id()),
    }
}

/// "VRAM  Chat 5.2 GB · Audio 1.1 GB"; a side that holds nothing is left out.
#[must_use]
pub fn status_text(sample: VramSample, audio_loaded: bool, baseline_mb: Option<u32>) -> String {
    let mut parts = Vec::new();
    if let Some(chat) = sample.chat_mb {
        parts.push(format!("Chat {}", size_text(chat)));
    }
    if audio_loaded {
        let audio = sample.app_mb.saturating_sub(baseline_mb.unwrap_or(0));
        parts.push(format!("Audio {}", size_text(audio)));
    }
    if parts.is_empty() {
        "VRAM  no models loaded".into()
    } else {
        format!("VRAM  {}", parts.join("  ·  "))
    }
}

#[cfg(test)]
#[path = "vram_watch_tests.rs"]
mod tests;
