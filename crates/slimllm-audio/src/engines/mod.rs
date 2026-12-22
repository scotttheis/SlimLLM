//! The real speech engines (task 9.5): Kokoro, Qwen3-TTS CustomVoice and VibeVoice, all
//! through the `any-tts` crate. Models are found from the built-in list
//! (`audio_models.toml`) under `[audio] models_dir`; only files that exist with the right size
//! count as installed. Run time reads `.safetensors`, `.json` and tokenizer files only.

mod adapter;
#[allow(dead_code)]
// Parts are used by the parity tests only (conditioning outputs, golden checks).
pub mod indextts;
mod kokoro;
pub mod pt;
mod qwen;
mod qwen_base;
mod qwen_base_cache;
/// Qwen3-TTS Base x-vector cloning; tensors use `[batch, sequence, hidden]` layout.
pub mod qwen_clone;
mod vibevoice;

use std::path::{Path, PathBuf};

use any_tts::DeviceSelection;
use slimllm_core::audio_config::AudioConfig;
use slimllm_core::models::places::Places;

use crate::error::AudioError;
use crate::manifest::{Manifest, ModelSpec};
use crate::traits::{Device, EngineFactory, ModelEntry, SpeechEngine};

pub use kokoro::voice_packs as kokoro_voice_packs;

pub(crate) fn to_selection(device: Device) -> DeviceSelection {
    match device {
        #[cfg(target_os = "macos")]
        Device::Gpu => DeviceSelection::Metal(0),
        #[cfg(not(target_os = "macos"))]
        Device::Gpu => DeviceSelection::Cuda(0),
        Device::Cpu => DeviceSelection::Cpu,
    }
}

/// Rough VRAM each engine needs on the GPU, from the 9.5 real test (docs/ENVIRONMENT.md).
/// Shown before loading.
fn approx_vram_mb(engine: &str) -> u32 {
    crate::manifest::approximate_vram_mib(engine)
        .and_then(|mib| u32::try_from(mib).ok())
        .unwrap_or(0)
}

/// Finds and loads the engines this build knows. User files and installed models can be separate.
pub struct RealFactory {
    data_dir: PathBuf,
    install_dir: PathBuf,
}

impl RealFactory {
    pub fn new(data_dir: impl Into<PathBuf>) -> Self {
        let data_dir = data_dir.into();
        Self {
            install_dir: data_dir.clone(),
            data_dir,
        }
    }

    pub fn new_with_install_dir(
        data_dir: impl Into<PathBuf>,
        install_dir: impl Into<PathBuf>,
    ) -> Self {
        Self {
            data_dir: data_dir.into(),
            install_dir: install_dir.into(),
        }
    }

    /// Why a listed model is not ready: what is missing and what to do. `None` when it is.
    #[must_use]
    pub fn problem(spec: &ModelSpec, models_dir: &Path) -> Option<String> {
        crate::model_files::problem(spec, models_dir)
    }

    /// [`Self::problem`], looking at found copies in the places registry of `data_dir` first.
    #[must_use]
    pub fn problem_at(spec: &ModelSpec, models_dir: &Path, data_dir: &Path) -> Option<String> {
        crate::model_files::problem_at(spec, models_dir, data_dir)
    }

    /// Whether this build has an engine for the model list entry.
    #[must_use]
    pub fn can_run(spec: &ModelSpec) -> bool {
        crate::model_files::engine_supported(&spec.engine)
    }
}

impl EngineFactory for RealFactory {
    fn installed(&self, cfg: &AudioConfig) -> Vec<ModelEntry> {
        let Ok(manifest) = Manifest::built_in() else {
            return Vec::new();
        };
        let models_dir = cfg.resolve_models_dir(&self.install_dir);
        let places = Places::load(&self.data_dir);
        manifest
            .models
            .iter()
            .filter(|spec| Self::can_run(spec))
            .filter(|spec| {
                crate::model_files::problem_with(spec, &models_dir, &self.data_dir, &places)
                    .is_none()
            })
            .map(|spec| ModelEntry {
                id: spec.id.clone(),
                engine: spec.engine.clone(),
                dir: crate::model_files::model_dir(spec, &models_dir, &places),
                approx_vram_mb: approx_vram_mb(&spec.engine),
            })
            // The user's own folders ("Add my own model"), while they still check out.
            .chain(
                crate::own_models::list(&self.data_dir)
                    .into_iter()
                    .filter(|own| crate::model_files::engine_supported(&own.engine))
                    .filter(|own| crate::own_models::check_folder(&own.dir).is_ok())
                    .map(|own| ModelEntry {
                        approx_vram_mb: approx_vram_mb(&own.engine),
                        id: own.id,
                        engine: own.engine,
                        dir: own.dir,
                    }),
            )
            .collect()
    }

    fn load(
        &self,
        model: &ModelEntry,
        device: Device,
    ) -> Result<Box<dyn SpeechEngine>, AudioError> {
        // The CUDA libraries are delay-loaded (task 18.1): check them before the first GPU
        // call, which would otherwise end the program when one is missing.
        #[cfg(windows)]
        if device == Device::Gpu {
            slimllm_core::cuda_libs::check(&self.install_dir).map_err(AudioError::Engine)?;
        }
        if model.engine == qwen_base::ENGINE_ID
            || (model.engine == "qwen3-tts" && qwen_base::is_base_folder(&model.dir))
        {
            let cache = self.data_dir.join("audio").join("clone_cache");
            return Ok(Box::new(qwen_base::load(&model.dir, device, Some(cache))?));
        }
        if model.engine == "indextts2" {
            let converted =
                crate::model_files::converted_dir(&self.data_dir, &model.id, &model.dir);
            return Ok(Box::new(indextts::engine::IndexTts2Engine::load(
                &model.dir,
                &converted,
                device,
                Some(
                    self.data_dir
                        .join("audio")
                        .join("clone_cache")
                        .join("indextts2"),
                ),
            )?));
        }
        let cleanup = if device == Device::Gpu {
            Some(adapter::DeviceCleanup(
                to_selection(device)
                    .resolve()
                    .map_err(|error| AudioError::Engine(error.to_string()))?,
            ))
        } else {
            None
        };
        let mut engine = match model.engine.as_str() {
            "kokoro" => {
                let converted =
                    crate::model_files::converted_dir(&self.data_dir, &model.id, &model.dir);
                kokoro::load(&model.dir, &converted, device)?
            }
            "qwen3-tts" => qwen::load(&model.dir, device)?,
            "vibevoice" => vibevoice::load(&model.dir, device)?,
            other => return Err(AudioError::UnknownModel(other.to_owned())),
        };
        engine.cleanup = cleanup;
        Ok(Box::new(engine))
    }
}

#[cfg(test)]
#[path = "mod_tests.rs"]
mod tests;
