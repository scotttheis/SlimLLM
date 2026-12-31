//! Audio model and GPU lease work. All long-running operations use the app runtime.

use std::path::PathBuf;
use std::sync::{Arc, Mutex, RwLock};

use slimllm_audio::lease::{self as gpu, Clock, EngineHost, GpuProbe, TakenGpu};
use slimllm_audio::narrators::NarratorStore;
use slimllm_audio::traits::{Device, EngineFactory, ModelEntry, SpeechEngine};
use slimllm_core::audio_config::AudioConfig;
use slimllm_core::paths::AppPaths;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::audio_state::{AudioAction, AudioReply};
use crate::backend::ReplySender;
use crate::state::{GuiState, Reply};

#[path = "audio_backend_generation.rs"]
mod generation;
#[path = "audio_narr_backend.rs"]
mod narrator_ops;
#[path = "audio_backend_parts.rs"]
mod parts;
#[path = "audio_picker_backend.rs"]
mod picker_ops;
#[path = "audio_saved_backend.rs"]
mod saved_ops;
#[path = "audio_words_backend.rs"]
mod word_ops;

pub use crate::AudioOptions;
use parts::give_back;

struct Shared {
    engine: Option<Box<dyn SpeechEngine>>,
    taken: Option<TakenGpu>,
    closing: bool,
}

/// Owns the loaded Audio engine and performs lease operations away from the window thread.
pub struct AudioBackend {
    rt: Handle,
    tx: ReplySender,
    config: AudioConfig,
    paths: AppPaths,
    factory: Arc<dyn EngineFactory>,
    host: Arc<dyn EngineHost>,
    probe: Arc<dyn GpuProbe>,
    clock: Arc<dyn Clock>,
    shared: Arc<Mutex<Shared>>,
    gen_backend: crate::audio_gen_backend::AudioGenBackend,
    narrator_store: Arc<RwLock<NarratorStore>>,
    narrator_load_error: Option<String>,
    model_names: slimllm_audio::builtin::ModelNames,
    operation: Option<JoinHandle<()>>,
    /// Tells the window when the GPU lease changes (started by `tick`).
    lease_watch: Option<JoinHandle<()>>,
    /// Stops the running model download (task 9.18).
    download_cancel: Option<slimllm_audio::Cancel>,
}

/// Where the download keeps its ready-made narrator clips: inside the app on a Mac, beside
/// the program elsewhere.
fn packaged_narrators_dir() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let folder = exe.parent()?;
    if cfg!(target_os = "macos") {
        Some(folder.parent()?.join("Resources/narrators"))
    } else {
        Some(folder.join("narrators"))
    }
}

impl AudioBackend {
    pub fn new(rt: Handle, tx: ReplySender, options: AudioOptions) -> Self {
        slimllm_audio::session::sweep_left_over();
        let books_dir = options.config.resolve_books_dir(options.paths.data_dir());
        let data_dir = options.paths.data_dir().to_path_buf();
        let (store, narrator_load_error) = match NarratorStore::load(&data_dir) {
            Ok(store) => (store, None),
            Err(error) => (NarratorStore::empty(&data_dir), Some(error.to_string())),
        };
        let mut store = store;
        let mut narrator_load_error = narrator_load_error;
        if narrator_load_error.is_none()
            && let Some(clips) = packaged_narrators_dir()
            && let Err(error) =
                slimllm_audio::builtin::seed_packaged_narrators(&data_dir, &clips, &mut store)
        {
            narrator_load_error = Some(error.to_string());
        }
        if narrator_load_error.is_none() {
            // Each installed model's own voices become narrators, once.
            let installed = options.factory.installed(&options.config);
            if let Err(error) =
                slimllm_audio::builtin::seed_builtin_narrators(&data_dir, &mut store, &installed)
            {
                narrator_load_error = Some(error.to_string());
            }
        }
        let model_names = slimllm_audio::builtin::ModelNames::load(&data_dir).unwrap_or_default();
        let narrator_store = Arc::new(RwLock::new(store));
        let ffmpeg_program = options.config.ffmpeg.clone();
        let format = options.config.export_format;
        let wake_tx = tx.clone();
        let wake: Arc<dyn Fn() + Send + Sync> = Arc::new(move || wake_tx.wake());
        let mut gen_backend = crate::audio_gen_backend::AudioGenBackend::new(
            Arc::new(crate::audio_gen_backend::real_output),
            ffmpeg_program,
            books_dir,
            format,
            wake,
        );
        gen_backend.set_narrator_store(Arc::clone(&narrator_store));
        Self {
            rt,
            tx,
            config: options.config,
            paths: options.paths,
            factory: options.factory,
            host: options.host,
            probe: options.probe,
            clock: options.clock,
            shared: Arc::new(Mutex::new(Shared {
                engine: None,
                taken: None,
                closing: false,
            })),
            gen_backend,
            narrator_store,
            narrator_load_error,
            model_names,
            operation: None,
            lease_watch: None,
            download_cancel: None,
        }
    }

    pub fn initialize(&self, state: &mut GuiState) {
        state.audio.enabled = self.config.enabled;
        state.audio.confirm_unload = self.config.confirm_unload;
        state.audio.device = self.config.run_on();
        state.audio.generation.export_format = self.gen_backend.default_format();
        state.audio.models = self.factory.installed(&self.config);
        state.audio.model_labels = state
            .audio
            .models
            .iter()
            .map(|model| (model.id.clone(), self.model_names.display(&model.id)))
            .collect();
        self.refresh_picker(state);
        if let Ok(store) = self.narrator_store.read() {
            state.audio.narrators.narrators = store.narrators().to_vec();
        }
        if let Some(error) = self.narrator_load_error.as_ref() {
            state.audio.narrators.message = Some(error.clone());
        }
        // The saved choice stays unless its model is gone.
        let models = &state.audio.models;
        let chosen = state.audio.selected_model.as_ref();
        if chosen.is_none_or(|id| !models.is_empty() && models.iter().all(|m| &m.id != id)) {
            state.audio.selected_model = models.first().map(|model| model.id.clone());
        }
        state.audio.sync_narrator_engine();
    }

    pub fn perform(&mut self, state: &mut GuiState, action: AudioAction) {
        match action {
            AudioAction::Gen(action) => self.perform_generation(state, action),
            AudioAction::Narrator(action) => self.perform_narrator(state, action),
            AudioAction::Words(action) => self.perform_words(state, action),
            AudioAction::SavedBook(action) => self.perform_saved_book(state, action),
            AudioAction::Picker(action) => self.perform_picker(state, action),
            AudioAction::Load { model, device } => self.load(model, device),
            AudioAction::Unload => self.unload(state),
            AudioAction::Release => self.release(state),
            AudioAction::RenameModel { id, name } => self.rename_model(state, &id, &name),
        }
    }

    fn rename_model(&mut self, state: &mut GuiState, id: &str, name: &str) {
        match self.model_names.rename(id, name) {
            Ok(()) => {
                state
                    .audio
                    .model_labels
                    .insert(id.to_owned(), self.model_names.display(id));
            }
            Err(error) => state.audio.error = Some(error.to_string()),
        }
    }

    fn load(&mut self, model: ModelEntry, device: Device) {
        let (factory, host, probe, clock, paths, shared, tx) = (
            Arc::clone(&self.factory),
            Arc::clone(&self.host),
            Arc::clone(&self.probe),
            Arc::clone(&self.clock),
            self.paths.clone(),
            Arc::clone(&self.shared),
            self.tx.clone(),
        );
        self.operation = Some(self.rt.spawn(async move {
            let mut vram_before_mb = None;
            let mut vram_free_mb = None;
            let mut vram_after_mb = None;
            let mut previous_models = Vec::new();
            let mut presets = Vec::new();
            let mut result: Result<(), String> = Ok(());
            if device == Device::Gpu {
                match gpu::take_gpu(host.as_ref(), probe.as_ref(), &paths, &model.id).await {
                    Ok(taken) => {
                        vram_before_mb = taken.vram_before_mb;
                        vram_free_mb = taken.vram_free_mb;
                        previous_models = taken.previous_models.clone();
                        let mut cleanup = Some(taken);
                        let stored = if let Ok(mut shared) = shared.lock() {
                            if shared.closing {
                                false
                            } else {
                                shared.taken = cleanup.take();
                                true
                            }
                        } else {
                            false
                        };
                        if !stored {
                            if let Some(taken) = cleanup {
                                match give_back(taken, &host, &probe, &clock, &paths).await {
                                    Ok(report) => vram_after_mb = report.vram_after_mb,
                                    Err(error) => {
                                        result = Err(format!(
                                            "Audio is closing and could not return the GPU: {error}"
                                        ));
                                    }
                                }
                            }
                            if result.is_ok() {
                                result = Err("Audio is closing.".into());
                            }
                        }
                    }
                    Err(error) => result = Err(error.to_string()),
                }
            }
            if result.is_ok() {
                let load_model = model.clone();
                match tokio::task::spawn_blocking(move || factory.load(&load_model, device)).await {
                    Ok(Ok(engine)) => {
                        presets = engine.presets();
                        let mut engine = Some(engine);
                        let stored = if let Ok(mut shared) = shared.lock() {
                            if shared.closing {
                                false
                            } else {
                                shared.engine = engine.take();
                                true
                            }
                        } else {
                            false
                        };
                        if !stored {
                            drop(engine);
                            result = Err("Audio is closing.".into());
                        }
                    }
                    Ok(Err(error)) => result = Err(error.to_string()),
                    Err(error) => result = Err(format!("Audio model load failed: {error}")),
                }
            }
            if result.is_err() {
                let taken = shared
                    .lock()
                    .ok()
                    .and_then(|mut shared| shared.taken.take());
                if let Some(taken) = taken {
                    match give_back(taken, &host, &probe, &clock, &paths).await {
                        Ok(report) => vram_after_mb = report.vram_after_mb,
                        Err(error) => {
                            if let Err(load_error) = &mut result {
                                load_error
                                    .push_str(&format!("; could not return the GPU: {error}"));
                            }
                        }
                    }
                }
            }
            let lease = crate::audio_lease::read(&paths);
            tx.send(
                0,
                Reply::Audio(AudioReply::Loaded {
                    model: model.id,
                    device,
                    result,
                    engine: model.engine,
                    presets,
                    lease,
                    vram_before_mb,
                    vram_free_mb,
                    vram_after_mb,
                    previous_models,
                }),
            );
        }));
    }
}

#[cfg(test)]
#[path = "audio_backend_tests.rs"]
mod tests;
