//! Qwen3-TTS Base: copies a voice from a short reference clip (`VoiceRef::Clip`). With the
//! clip's transcript it uses ICL (the clip's codec tokens plus its text); without one it uses
//! the speaker vector only and says so in the log. The result of reading a clip is cached in
//! memory and, when a cache folder is known, on disk (VOICE_CLONE_PLAN §3).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use any_tts::models::qwen3_tts::Qwen3TtsModel;
use any_tts::models::qwen3_tts::model::CodeGenOptions;
use any_tts::{DType, ModelType, TtsConfig, TtsModel};
use candle_core::Device as CandleDevice;
use sha2::{Digest, Sha256};

use super::adapter::DeviceCleanup;
use super::qwen_base_cache::{read_cached, write_cached};
use super::qwen_clone::{
    CloneMode, ClonePrompt, codec_encoder::ClipCodeEncoder, make_clone_prompt, speak_cloned,
    speaker_encoder::SpeakerEncoder,
};
use super::to_selection;
use crate::error::AudioError;
use crate::traits::{Cancel, Device, EngineInfo, SpeakRequest, SpeechEngine, VoiceRef};
use crate::wavio::read_wav;

/// Engine id shared by both Base sizes, so a clip narrator works with either.
pub const ENGINE_ID: &str = "qwen3-tts-clone";
const SAMPLE_RATE: u32 = 24_000;
const LANGUAGE: &str = "English";
const MAX_FRAMES: usize = 2048;

/// Whether the model folder is a Base (cloning) model, read from its `config.json`.
#[must_use]
pub fn is_base_folder(dir: &Path) -> bool {
    std::fs::read_to_string(dir.join("config.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
        .and_then(|json| json.get("tts_model_type")?.as_str().map(|t| t == "base"))
        .unwrap_or(false)
}

pub struct QwenBaseEngine {
    info: EngineInfo,
    model: Qwen3TtsModel,
    speaker: SpeakerEncoder,
    clip_codes: ClipCodeEncoder,
    /// Names the model size in cache keys: the vectors differ in width between sizes.
    model_name: String,
    /// Main weights' size and modified time; part of the cache key.
    model_stamp: String,
    cache_dir: Option<PathBuf>,
    memory: HashMap<String, ClonePrompt>,
    // Last on purpose: synchronize after every tensor above queued its CUDA frees.
    _cleanup: Option<DeviceCleanup>,
}

/// Loads a Base model folder. `cache_dir` is where clip results are kept between runs.
pub fn load(
    dir: &Path,
    device: Device,
    cache_dir: Option<PathBuf>,
) -> Result<QwenBaseEngine, AudioError> {
    let (candle_device, dtype) = match device {
        Device::Gpu => (
            to_selection(device)
                .resolve()
                .map_err(|e| AudioError::Engine(e.to_string()))?,
            DType::BF16,
        ),
        Device::Cpu => (CandleDevice::Cpu, DType::F32),
    };
    let config = TtsConfig::new(ModelType::Qwen3Tts)
        .with_model_path(dir.display().to_string())
        .with_device(to_selection(device))
        .with_dtype(dtype);
    let model = Qwen3TtsModel::load(config)
        .map_err(|error| AudioError::Engine(format!("Qwen3-TTS Base did not load: {error}")))?;
    let speaker = SpeakerEncoder::load(dir, &candle_device)?;
    let clip_codes = ClipCodeEncoder::load(&dir.join("speech_tokenizer"), &candle_device)?;
    let model_name = dir
        .file_name()
        .map_or_else(|| "base".into(), |n| n.to_string_lossy().into_owned());
    let model_stamp = weights_stamp(dir);
    let info = EngineInfo {
        id: ENGINE_ID.into(),
        name: format!("Qwen3-TTS Base ({model_name})"),
        sample_rate: SAMPLE_RATE,
        can_clone: true,
        has_presets: false,
        takes_style: false,
        native_speed: false,
        streams: false,
    };
    let cleanup = (device == Device::Gpu).then(|| DeviceCleanup(candle_device));
    Ok(QwenBaseEngine {
        info,
        model,
        speaker,
        clip_codes,
        model_name,
        model_stamp,
        cache_dir,
        memory: HashMap::new(),
        _cleanup: cleanup,
    })
}

/// Size and modified time of the main weights, so replaced weights in the same folder (for
/// example a user's own model) never reuse vectors made by the old ones.
fn weights_stamp(dir: &Path) -> String {
    std::fs::metadata(dir.join("model.safetensors")).map_or_else(
        |_| String::new(),
        |meta| {
            let modified = meta
                .modified()
                .ok()
                .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(0, |since| since.as_secs());
            format!("{}-{modified}", meta.len())
        },
    )
}

impl QwenBaseEngine {
    fn prompt_for(
        &mut self,
        wav: &Path,
        transcript: Option<&str>,
    ) -> Result<ClonePrompt, AudioError> {
        let transcript = transcript.map(str::trim).filter(|t| !t.is_empty());
        let mut hasher = Sha256::new();
        hasher.update(self.model_stamp.as_bytes());
        hasher.update([0]);
        hasher.update(std::fs::read(wav)?);
        hasher.update([0]);
        hasher.update(transcript.unwrap_or("").as_bytes());
        let key = format!("{}-{}", self.model_name, hex::encode(hasher.finalize()));
        if let Some(found) = self.memory.get(&key) {
            return Ok(found.clone());
        }
        if let Some(found) = self.cache_dir.as_deref().and_then(|d| read_cached(d, &key)) {
            self.memory.insert(key, found.clone());
            return Ok(found);
        }
        let (samples, rate) = read_wav(wav)?;
        let clip_name = wav
            .file_stem()
            .map_or_else(|| "clip".into(), |n| n.to_string_lossy().into_owned());
        let prompt = make_clone_prompt(
            &self.speaker,
            Some(&mut self.clip_codes),
            &samples,
            rate,
            CloneMode::Auto,
            &clip_name,
            transcript,
        )?;
        if let Some(message) = &prompt.message {
            tracing::info!(clip = %clip_name, "{message}");
        }
        if let Some(dir) = &self.cache_dir {
            write_cached(dir, &key, &prompt);
        }
        self.memory.insert(key, prompt.clone());
        Ok(prompt)
    }
}

impl SpeechEngine for QwenBaseEngine {
    fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn presets(&self) -> Vec<String> {
        Vec::new()
    }

    fn synthesize(
        &mut self,
        req: &SpeakRequest,
        cancel: &Cancel,
        sink: &mut dyn FnMut(&[f32]),
    ) -> Result<(), AudioError> {
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        let VoiceRef::Clip { wav, transcript } = req.voice else {
            return Err(AudioError::Engine(
                "Qwen3-TTS Base copies a voice from a reference clip (.wav); add a clip narrator \
                 for it"
                    .into(),
            ));
        };
        let prompt = self.prompt_for(wav, transcript.as_deref())?;
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        let options = CodeGenOptions {
            max_tokens: MAX_FRAMES,
            ..CodeGenOptions::default()
        };
        let audio = speak_cloned(&self.model, &prompt, req.text, LANGUAGE, &options)?;
        if cancel.is_cancelled() {
            return Err(AudioError::Cancelled);
        }
        sink(&audio);
        Ok(())
    }
}

#[cfg(test)]
#[path = "qwen_base_tests.rs"]
mod tests;
