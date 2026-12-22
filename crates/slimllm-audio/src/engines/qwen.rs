//! Qwen3-TTS 1.7B CustomVoice: named preset speakers and an optional style text. The library
//! has no cloning path for it (9.1), so reference clips and voice prompts are refused with a
//! clear message. It has no speed control; the worker stretches the audio instead.

use std::path::Path;

use any_tts::{ModelType, SynthesisRequest, TtsConfig, TtsModel};

use super::adapter::{AnyTtsEngine, BuildRequest};
use super::to_selection;
use crate::error::AudioError;
use crate::traits::{Device, EngineInfo, SpeakRequest, VoiceRef};

const SAMPLE_RATE: u32 = 24_000;
const LANGUAGE: &str = "English";

pub fn load(dir: &Path, device: Device) -> Result<AnyTtsEngine, AudioError> {
    // The model folder is read as a whole: config, tokenizer.json, safetensors weights and
    // the speech_tokenizer folder. Only safetensors exist in it; pickle files are never read.
    let config = TtsConfig::new(ModelType::Qwen3Tts)
        .with_model_path(dir.display().to_string())
        .with_device(to_selection(device));
    let model = any_tts::models::qwen3_tts::Qwen3TtsModel::load(config)
        .map_err(|error| AudioError::Engine(format!("Qwen3-TTS did not load: {error}")))?;
    let voices = model.supported_voices();
    let info = EngineInfo {
        id: "qwen3-tts".into(),
        name: "Qwen3-TTS 1.7B CustomVoice".into(),
        sample_rate: SAMPLE_RATE,
        can_clone: false,
        has_presets: true,
        takes_style: true,
        native_speed: false,
        streams: false,
    };
    Ok(AnyTtsEngine::new(info, Box::new(model), voices, build()))
}

fn build() -> BuildRequest {
    Box::new(|req: &SpeakRequest, voices: &[String]| {
        let VoiceRef::Preset(name) = req.voice else {
            return Err(AudioError::Engine(
                "Qwen3-TTS CustomVoice has named speakers only; cloning from a clip or a \
                 voice prompt is not available in this engine"
                    .into(),
            ));
        };
        if !voices.contains(name) {
            return Err(AudioError::UnknownVoice(name.clone()));
        }
        let mut request = SynthesisRequest::new(req.text)
            .with_language(LANGUAGE)
            .with_voice(name.as_str());
        if let Some(style) = req.style.map(str::trim).filter(|s| !s.is_empty()) {
            request = request.with_instruct(style);
        }
        Ok(request)
    })
}
