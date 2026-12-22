//! Qwen3-TTS Base voice cloning components.

use any_tts::models::qwen3_tts::model::{CodeGenOptions, Qwen3TtsModel};
use serde::{Deserialize, Serialize};

use crate::error::AudioError;

mod prompt;

/// Speech-tokenizer Mimi encoder: mono 24 kHz samples `[N]` to codec IDs `[frames, 16]`.
pub mod codec_encoder;
/// Official 24 kHz speaker mel: mono samples `[N]` to CPU F32 features `[1, frames, 128]`.
pub mod mel;
/// ECAPA-TDNN speaker encoder: mono 24 kHz samples `[N]` to F32 speaker vector `[enc_dim]`.
pub mod speaker_encoder;

/// Clone behavior using a speaker vector `[enc_dim]` and optional codec IDs `[frames, 16]`.
/// Serialized as `auto`, `xvector`, or `icl`.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CloneMode {
    /// Use transcript-driven ICL codes `[frames, 16]` when available, else x-vector `[enc_dim]`.
    #[default]
    Auto,
    /// Use only the speaker vector `[enc_dim]` for cloning.
    XVector,
    /// Use speaker vector `[enc_dim]` and reference clip codes `[frames, 16]` when text is available.
    Icl,
}

/// Speaker vector `[enc_dim]`, optional reference codes `[frames, 16]`, and a user message.
#[derive(Debug, Clone, PartialEq)]
pub struct ClonePrompt {
    /// Speaker embedding produced by the Base model's encoder, `[enc_dim]` F32.
    pub speaker: Vec<f32>,
    /// ICL reference payload when selected and a non-empty transcript was available.
    pub icl: Option<IclPrompt>,
    /// User-visible notice, such as the voice-only fallback when reference text is missing.
    pub message: Option<String>,
}

/// ICL reference clip: frame-major codec IDs `[frames, 16]` and its transcript.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IclPrompt {
    /// Codec IDs for the reference clip, `[frames, 16]`.
    pub codes: Vec<[u32; 16]>,
    /// Reference transcript paired with those codec frames.
    pub ref_text: String,
}

/// Resamples mono F32 clip samples `[N]` to 24 kHz if needed, then extracts a speaker vector
/// `[enc_dim]` and optional ICL codec IDs `[frames, 16]`.
///
/// Provide a clip-code encoder only when `mode` and `reference_text` select ICL. `clip_name`
/// identifies the source clip in the missing-transcript fallback message.
pub fn make_clone_prompt(
    encoder: &speaker_encoder::SpeakerEncoder,
    clip_code_encoder: Option<&mut codec_encoder::ClipCodeEncoder>,
    samples: &[f32],
    sample_rate: u32,
    mode: CloneMode,
    clip_name: &str,
    reference_text: Option<&str>,
) -> Result<ClonePrompt, AudioError> {
    prompt::make_clone_prompt(
        encoder,
        clip_code_encoder,
        samples,
        sample_rate,
        mode,
        clip_name,
        reference_text,
    )
}

/// Speaks `text` from a speaker vector `[enc_dim]` and optional ICL codec IDs `[frames, 16]`,
/// returning mono F32 samples `[N]` at 24 kHz.
pub fn speak_cloned(
    model: &Qwen3TtsModel,
    prompt: &ClonePrompt,
    text: &str,
    language: &str,
    options: &CodeGenOptions,
) -> Result<Vec<f32>, AudioError> {
    prompt::speak_cloned(model, prompt, text, language, options)
}
