//! The real voice encoder: Pocket TTS's Mimi speaker encoder run through `ptts`/`xn` on the CPU.
//! Needs the gated cloning weights (`pocket-tts-cloning` in `voice_models.toml`). Only
//! `slimllm voice prepare` uses it; the running app loads the finished voice files instead.

use std::collections::HashMap;
use std::path::Path;

use ptts::tts_model::MimiEnc;
use xn::Tensor;

use crate::error::{Result, VoiceError};
use crate::manifest::{Manifest, default_dir, ensure_loadable, verify_file};
use crate::prepare::{ENCODER_RATE, VoiceEncoder};

type Q = xn::Unquantized<f32, xn::CpuDevice>;

pub struct PtsEncoder {
    encoder: MimiEnc<Q>,
    model_ext: String,
}

fn model_error(error: impl std::fmt::Display) -> VoiceError {
    VoiceError::Model(error.to_string())
}

impl PtsEncoder {
    /// Loads the cloning model from `<models_dir>/pocket-tts-cloning`, after checking every
    /// pinned file's hash. The folder holds `config.json`, `tokenizer.json`, `model.safetensors`.
    pub fn load(models_dir: &Path) -> Result<Self> {
        Self::load_from(&default_dir("pocket-tts-cloning", models_dir)?)
    }

    /// Like [`Self::load`], from the model's own folder (a registered place or the default).
    pub fn load_from(dir: &Path) -> Result<Self> {
        let manifest = Manifest::built_in()?;
        let spec = manifest
            .model("pocket-tts-cloning")
            .ok_or_else(|| VoiceError::Manifest("pocket-tts-cloning is not listed".into()))?;
        for file in &spec.files {
            verify_file(&dir.join(&file.path), file)?;
        }
        let weights = dir.join("model.safetensors");
        let config_path = dir.join("config.json");
        ensure_loadable(&weights.to_string_lossy())?;
        let config = ptts::checkpoint::read_config(&config_path).map_err(model_error)?;
        let model_ext = config.model_ext().unwrap_or_else(|| "unknown".to_string());
        let device = xn::CpuDevice;
        let weights = ptts::loader::load_weights::<Q>(&weights, &device).map_err(model_error)?;
        let encoder = MimiEnc::<Q>::load(&weights, &config).map_err(model_error)?;
        Ok(Self { encoder, model_ext })
    }
}

impl VoiceEncoder for PtsEncoder {
    fn encode_to_file(&mut self, pcm_24k: &[f32], out: &Path) -> Result<()> {
        let mut pcm = pcm_24k.to_vec();
        ptts::utils::normalize_loudness(&mut pcm, ENCODER_RATE).map_err(model_error)?;
        let device = xn::CpuDevice;
        let input = Tensor::from_vec(pcm, (1, 1, ()), &device).map_err(model_error)?;
        let embedding = self.encoder.encode_audio(&input).map_err(model_error)?;
        let tensors = HashMap::from([("emb".to_string(), xn::TypedTensor::F32(embedding))]);
        let info = HashMap::from([("model_ext".to_string(), self.model_ext.clone())]);
        xn::safetensors::save_with_data_info(&tensors, Some(info), out).map_err(model_error)
    }
}

/// The real cloning encoder, loaded only when a voice has to be made.
#[must_use]
pub fn real_encoder(data_dir: &Path) -> crate::prepare::EncoderFactory {
    let data_dir = data_dir.to_path_buf();
    std::sync::Arc::new(move |models: &Path| {
        let places = slimllm_core::models::places::Places::load(&data_dir);
        let folder = crate::manifest::model_folder("pocket-tts-cloning", models, &places);
        PtsEncoder::load_from(&folder)
            .map(|encoder| Box::new(encoder) as Box<dyn VoiceEncoder>)
            .map_err(|e| e.to_string())
    })
}

/// The cloning model's pinned revision, recorded next to each prepared voice.
#[must_use]
pub fn cloning_revision() -> String {
    Manifest::built_in()
        .ok()
        .and_then(|m| {
            m.model("pocket-tts-cloning")
                .map(|m| m.source_revision.clone())
        })
        .unwrap_or_default()
}
