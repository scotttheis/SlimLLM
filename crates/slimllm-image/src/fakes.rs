//! Test doubles for the engine and the memory probe. Public so GUI and MCP tests can use them.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use crate::{
    api::{BoxFut, Cancel, ImageEngine, Phase, Picture, Progress, Request, Variant},
    error::{ImageError, Result},
    plan::{Memory, Plan},
};

pub use crate::fakes_probe::FakeProbe;

/// One call the fake engine received.
#[derive(Clone, Debug, PartialEq)]
pub enum Call {
    Prepare(Plan, Variant),
    Generate(Request),
    Stop,
}

/// A valid 8x8 PNG.
#[must_use]
pub fn tiny_png() -> Vec<u8> {
    let img = image::RgbaImage::from_pixel(8, 8, image::Rgba([200, 80, 40, 255]));
    let mut out = Vec::new();
    // Writing into a Vec cannot fail; an empty picture would only fail the test using it.
    let _ = img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png);
    out
}

pub struct FakeEngine {
    pub picture: Vec<u8>,
    pub steps: u32,
    pub step_delay: Duration,
    pub prepare_delay: Duration,
    pub fail_with: Option<String>,
    pub fail_memory_once: bool,
    pub fail_memory_always: bool,
    calls: Arc<Mutex<Vec<Call>>>,
    running: bool,
}

impl Default for FakeEngine {
    fn default() -> Self {
        Self {
            picture: tiny_png(),
            steps: 8,
            step_delay: Duration::ZERO,
            prepare_delay: Duration::ZERO,
            fail_with: None,
            fail_memory_once: false,
            fail_memory_always: false,
            calls: Arc::default(),
            running: false,
        }
    }
}

impl FakeEngine {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn picture(mut self, png: Vec<u8>) -> Self {
        self.picture = png;
        self
    }

    #[must_use]
    pub fn steps(mut self, steps: u32) -> Self {
        self.steps = steps;
        self
    }

    #[must_use]
    pub fn step_delay(mut self, delay: Duration) -> Self {
        self.step_delay = delay;
        self
    }

    /// How long starting the engine takes.
    #[must_use]
    pub fn prepare_delay(mut self, delay: Duration) -> Self {
        self.prepare_delay = delay;
        self
    }

    #[must_use]
    pub fn fail_with(mut self, message: &str) -> Self {
        self.fail_with = Some(message.to_string());
        self
    }

    #[must_use]
    pub fn fail_memory_once(mut self) -> Self {
        self.fail_memory_once = true;
        self
    }

    #[must_use]
    pub fn fail_memory_always(mut self) -> Self {
        self.fail_memory_always = true;
        self
    }

    /// Shared record of what was called, usable after the engine is moved.
    #[must_use]
    pub fn calls(&self) -> Arc<Mutex<Vec<Call>>> {
        Arc::clone(&self.calls)
    }

    fn record(&self, call: Call) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(call);
    }
}

fn percent(step: u32, total: u32) -> u8 {
    let p = 10 + u64::from(step) * 80 / u64::from(total.max(1));
    u8::try_from(p.min(90)).unwrap_or(90)
}

impl ImageEngine for FakeEngine {
    fn prepare(&mut self, plan: &Plan, variant: Variant) -> BoxFut<'_, Result<()>> {
        self.record(Call::Prepare(plan.clone(), variant));
        self.running = true;
        let delay = self.prepare_delay;
        Box::pin(async move {
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
            Ok(())
        })
    }

    fn generate<'a>(
        &'a mut self,
        request: &'a Request,
        cancel: &'a Cancel,
        progress: &'a (dyn Fn(Progress) + Send + Sync),
    ) -> BoxFut<'a, Result<Picture>> {
        self.record(Call::Generate(request.clone()));
        Box::pin(async move {
            if let Some(message) = self.fail_with.take() {
                return Err(ImageError::Engine(message));
            }
            progress(Progress {
                phase: Phase::Starting,
                percent: 0,
            });
            progress(Progress {
                phase: Phase::Reading,
                percent: 5,
            });
            if self.fail_memory_once || self.fail_memory_always {
                self.fail_memory_once = false;
                return Err(ImageError::Engine(
                    "segment 2/34 failed during weight preparation: device memory precheck on CUDA0"
                        .to_string(),
                ));
            }
            for step in 1..=self.steps {
                if cancel.is_cancelled() {
                    return Err(ImageError::Cancelled);
                }
                if !self.step_delay.is_zero() {
                    tokio::time::sleep(self.step_delay).await;
                }
                progress(Progress {
                    phase: Phase::Drawing {
                        step,
                        total: self.steps,
                    },
                    percent: percent(step, self.steps),
                });
                if cancel.is_cancelled() {
                    return Err(ImageError::Cancelled);
                }
            }
            progress(Progress {
                phase: Phase::Finishing,
                percent: 95,
            });
            Ok(Picture {
                png: self.picture.clone(),
                size: request.size,
                seconds: 0.1,
            })
        })
    }

    fn child(&self) -> Option<(u32, String)> {
        self.running.then(|| (4242, "fake-sd".to_string()))
    }

    fn stop(&mut self) -> BoxFut<'_, ()> {
        self.record(Call::Stop);
        self.running = false;
        Box::pin(async {})
    }
}

/// A chat side for the GPU hand-off: records what it was asked to do.
pub struct FakeHost {
    models: Vec<String>,
    running: bool,
    calls: Arc<Mutex<Vec<String>>>,
}

impl FakeHost {
    /// `running`: the chat engine is up, with `models` loaded.
    #[must_use]
    pub fn new(running: bool, models: &[&str]) -> Self {
        Self {
            models: models.iter().map(|m| (*m).to_string()).collect(),
            running,
            calls: Arc::default(),
        }
    }

    /// "unload <model>", "stop_engine", "start_engine", in order.
    #[must_use]
    pub fn calls(&self) -> Arc<Mutex<Vec<String>>> {
        Arc::clone(&self.calls)
    }

    fn record(&self, text: String) {
        self.calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(text);
    }
}

impl slimllm_core::engine::handoff::EngineHost for FakeHost {
    fn loaded_models(
        &self,
    ) -> slimllm_core::engine::handoff::BoxFut<'_, slimllm_core::Result<Vec<String>>> {
        let models = if self.running {
            self.models.clone()
        } else {
            Vec::new()
        };
        Box::pin(async move { Ok(models) })
    }

    fn unload(
        &self,
        model: &str,
    ) -> slimllm_core::engine::handoff::BoxFut<'_, slimllm_core::Result<()>> {
        self.record(format!("unload {model}"));
        Box::pin(async { Ok(()) })
    }

    fn stop_engine(&self) -> slimllm_core::engine::handoff::BoxFut<'_, slimllm_core::Result<bool>> {
        self.record("stop_engine".to_string());
        let running = self.running;
        Box::pin(async move { Ok(running) })
    }

    fn start_engine(&self) -> slimllm_core::engine::handoff::BoxFut<'_, slimllm_core::Result<()>> {
        self.record("start_engine".to_string());
        Box::pin(async { Ok(()) })
    }
}

/// A graphics card whose used memory is always the same.
pub struct FakeGpu(pub Option<u32>);

impl slimllm_core::engine::handoff::GpuProbe for FakeGpu {
    fn used_mb(&self) -> Option<u32> {
        self.0
    }
}

/// A clock that never waits.
pub struct FakeClock;

impl slimllm_core::engine::handoff::Clock for FakeClock {
    fn sleep(&self, _duration: Duration) -> slimllm_core::engine::handoff::BoxFut<'_, ()> {
        Box::pin(async {})
    }
}

/// A clock that only moves when [`ManualClock::advance`] is called.
pub struct ManualClock {
    now: tokio::sync::watch::Sender<Duration>,
    sleeps: std::sync::atomic::AtomicUsize,
}

impl Default for ManualClock {
    fn default() -> Self {
        Self {
            now: tokio::sync::watch::channel(Duration::ZERO).0,
            sleeps: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}

impl ManualClock {
    pub fn advance(&self, by: Duration) {
        self.now.send_modify(|now| *now += by);
    }

    /// How many sleeps were started so far.
    #[must_use]
    pub fn sleeps(&self) -> usize {
        self.sleeps.load(std::sync::atomic::Ordering::SeqCst)
    }
}

impl slimllm_core::engine::handoff::Clock for ManualClock {
    fn sleep(&self, duration: Duration) -> slimllm_core::engine::handoff::BoxFut<'_, ()> {
        let deadline = *self.now.borrow() + duration;
        self.sleeps
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut now = self.now.subscribe();
        Box::pin(async move {
            let _ = now.wait_for(|t| *t >= deadline).await;
        })
    }
}

/// A ready `Images` over `engine` for front-end tests: fake memory, chat side, clock and a
/// model bundle that always "exists". Data lives under `paths`; the lease file is real.
#[must_use]
pub fn fake_images(
    rt: &tokio::runtime::Handle,
    paths: slimllm_core::paths::AppPaths,
    engine: FakeEngine,
) -> crate::ops::Images {
    let there = Arc::new(std::sync::atomic::AtomicBool::new(true));
    fake_images_improve(rt, paths, engine, there, 24000)
}

/// [`fake_images`] on a card of `total_mib`, where the Improve model is downloaded only while
/// `there` is true.
#[must_use]
pub fn fake_images_improve(
    rt: &tokio::runtime::Handle,
    paths: slimllm_core::paths::AppPaths,
    engine: FakeEngine,
    there: Arc<std::sync::atomic::AtomicBool>,
    total_mib: u32,
) -> crate::ops::Images {
    let models = paths.data_dir().join("fake-models");
    let dir = models.clone();
    let find: crate::worker_types::BundleFinder = Arc::new(move || {
        Ok(crate::bundle::ImageBundle {
            generation: crate::Catalog::built_in().unwrap().generation,
            id: "fake".into(),
            dir: dir.clone(),
            diffusion_model: dir.join("d"),
            vae: dir.join("v"),
            llm: dir.join("l"),
            llm_vision: None,
            lora_dir: dir.clone(),
            lora_file: String::new(),
        })
    });
    let deps = crate::worker_types::ImageDeps {
        paths,
        config: slimllm_core::config::Config::default(),
        engine: Box::new(engine),
        memory: Arc::new(FakeProbe::new(Memory {
            vram_total_mib: total_mib,
            vram_free_mib: 23500,
            ram_free_mib: 32000,
        })),
        host: Arc::new(FakeHost::new(true, &["chat-model"])),
        gpu: Arc::new(FakeGpu(Some(1000))),
        clock: Arc::new(ManualClock::default()),
        idle_release: Duration::from_secs(300),
        bundle_models_dir: models.clone(),
        engine_program: Arc::new(|| Some("sd-server".into())),
        cuda_ok: Arc::new(|| Ok(())),
        upscaler: Arc::new(crate::upscale::FakeUpscaler),
        improve_finder: {
            let find = Arc::clone(&find);
            Arc::new(
                move || match there.load(std::sync::atomic::Ordering::SeqCst) {
                    true => find(),
                    false => Err(crate::error::ImageError::NeedsImproveModel),
                },
            )
        },
    };
    crate::ops::Images::spawn_with(rt, deps, find)
}
