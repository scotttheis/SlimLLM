//! VibeVoice-1.5B: clones a voice from a short reference clip. Slow (about 6.6x slower than
//! real time in the 9.1 spike) and F32 only, so it is offered for short, special lines.
//! Research use only, no impersonation (THIRD_PARTY_MODELS.md).

use std::path::Path;

use any_tts::{DType, ModelType, SynthesisRequest, TtsConfig, TtsModel};

use super::adapter::{AnyTtsEngine, BuildRequest};
use super::to_selection;
use crate::error::AudioError;
use crate::traits::{Device, EngineInfo, SpeakRequest, VoiceRef};
use crate::wavio::read_wav;

const SAMPLE_RATE: u32 = 24_000;
// Values that worked in the 9.1 spike.
const CFG_SCALE: f64 = 1.3;
const MAX_TOKENS: usize = 600;
const TEMPERATURE: f64 = 0.7;
const MIN_CLIP_SECS: f32 = 3.0;

pub fn load(dir: &Path, device: Device) -> Result<AnyTtsEngine, AudioError> {
    // BF16 fails in the library's conv1d ("dtype mismatch"), so F32 it is.
    let config = TtsConfig::new(ModelType::VibeVoice)
        .with_model_path(dir.display().to_string())
        .with_dtype(DType::F32)
        .with_device(to_selection(device));
    let model = any_tts::models::vibevoice::VibeVoiceModel::load(config)
        .map_err(|error| AudioError::Engine(format!("VibeVoice did not load: {error}")))?;
    let info = EngineInfo {
        id: "vibevoice".into(),
        name: "VibeVoice 1.5B".into(),
        sample_rate: SAMPLE_RATE,
        can_clone: true,
        has_presets: false,
        takes_style: false,
        native_speed: false,
        streams: false,
    };
    Ok(AnyTtsEngine::new(
        info,
        Box::new(model),
        Vec::new(),
        build(),
    ))
}

fn build() -> BuildRequest {
    Box::new(|req: &SpeakRequest, _voices: &[String]| {
        let VoiceRef::Clip { wav, .. } = req.voice else {
            return Err(AudioError::Engine(
                "VibeVoice needs a reference clip (a .wav of at least 3 seconds)".into(),
            ));
        };
        let (samples, rate) = read_wav(wav)?;
        let reference = any_tts::ReferenceAudio::new(samples, rate);
        if reference.duration_secs() < MIN_CLIP_SECS {
            return Err(AudioError::Engine(format!(
                "the reference clip '{}' is {:.1} s long; at least {MIN_CLIP_SECS} s is needed",
                wav.display(),
                reference.duration_secs()
            )));
        }
        // The model expects dialogue lines; the 9.1 spike used this prefix for one speaker.
        let text = if req.text.trim_start().starts_with("Speaker") {
            req.text.to_owned()
        } else {
            format!("Speaker 1: {}", req.text)
        };
        Ok(SynthesisRequest::new(text)
            .with_reference_audio(reference)
            .with_cfg_scale(CFG_SCALE)
            .with_max_tokens(MAX_TOKENS)
            .with_temperature(TEMPERATURE))
    })
}
