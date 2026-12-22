//! Kokoro-82M: fast, 28 stock voices, speed is native. Weights and voice packs come from the
//! converted `.safetensors` files (`slimllm audio convert`), never from the original pickles.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use any_tts::{ModelType, SynthesisRequest, TtsConfig, TtsModel};
use candle_core::Device as CandleDevice;

use super::adapter::{AnyTtsEngine, BuildRequest};
use super::{pt, to_selection};
use crate::error::AudioError;
use crate::model_files::converted_file;
use crate::traits::{Device, EngineInfo, SpeakRequest, VoiceRef};

pub const WEIGHTS: &str = "kokoro-v1_0.pth";
const SAMPLE_RATE: u32 = 24_000;

/// Converted voice packs available for this model: `(name, path)`, sorted. `converted` is the
/// model's converted folder (`model_files::converted_dir`).
pub fn voice_packs(converted: &Path) -> Result<Vec<(String, PathBuf)>, AudioError> {
    let mut packs = Vec::new();
    if let Ok(entries) = std::fs::read_dir(converted.join("voices")) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|ext| ext == "safetensors")
                && let Some(stem) = path.file_stem().and_then(|stem| stem.to_str())
            {
                packs.push((stem.to_owned(), path));
            }
        }
    }
    packs.sort();
    Ok(packs)
}

/// The converted weights with candle's `.module.` (PyTorch DataParallel) marker removed from
/// every name, as the library expects, serialized in memory. The file on disk is unchanged.
fn weight_bytes(path: &Path) -> Result<Vec<u8>, AudioError> {
    crate::manifest::ensure_loadable(path)?;
    let failed = |error: &dyn std::fmt::Display| {
        AudioError::Engine(format!("Kokoro weights '{}': {error}", path.display()))
    };
    let tensors =
        candle_core::safetensors::load(path, &CandleDevice::Cpu).map_err(|error| failed(&error))?;
    let renamed: HashMap<String, _> = tensors
        .into_iter()
        .map(|(name, tensor)| (name.replace(".module.", "."), tensor))
        .collect();
    safetensors::tensor::serialize(
        renamed.iter().map(|(name, tensor)| (name.as_str(), tensor)),
        None,
    )
    .map_err(|error| failed(&error))
}

pub fn load(dir: &Path, converted: &Path, device: Device) -> Result<AnyTtsEngine, AudioError> {
    let weights = converted_file(converted, WEIGHTS);
    if !weights.is_file() {
        return Err(AudioError::Engine(format!(
            "Kokoro has not been converted yet: run `slimllm audio convert \"{}\"` (missing {})",
            dir.display(),
            weights.display()
        )));
    }
    let packs = voice_packs(converted)?;
    if packs.is_empty() {
        return Err(AudioError::Engine(format!(
            "no converted Kokoro voices found; run `slimllm audio convert \"{}\"`",
            dir.join("voices").display()
        )));
    }
    let mut config = TtsConfig::new(ModelType::Kokoro)
        .with_config_file(dir.join("config.json"))
        .with_weight_bytes("model.safetensors", weight_bytes(&weights)?)
        .with_device(to_selection(device));
    let mut names = Vec::new();
    for (name, path) in &packs {
        config = config.with_voice_bytes(name.as_str(), pt::pack_to_pt(path)?);
        names.push(name.clone());
    }
    let model = any_tts::models::kokoro::KokoroModel::load(config)
        .map_err(|error| AudioError::Engine(format!("Kokoro did not load: {error}")))?;
    let info = EngineInfo {
        id: "kokoro".into(),
        name: "Kokoro 82M".into(),
        sample_rate: SAMPLE_RATE,
        can_clone: false,
        has_presets: true,
        takes_style: false,
        native_speed: true,
        streams: true,
    };
    Ok(AnyTtsEngine::new(info, Box::new(model), names, build()))
}

fn build() -> BuildRequest {
    Box::new(|req: &SpeakRequest, voices: &[String]| {
        let VoiceRef::Preset(name) = req.voice else {
            return Err(AudioError::Engine(
                "Kokoro speaks with its stock voices only; pick a preset voice".into(),
            ));
        };
        if !voices.contains(name) {
            return Err(AudioError::UnknownVoice(name.clone()));
        }
        Ok(SynthesisRequest::new(req.text)
            .with_voice(name.as_str())
            .with_speed(f64::from(req.speed)))
    })
}
