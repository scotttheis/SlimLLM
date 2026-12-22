//! Reference-clip conditioning stages 1-6: audio rates, w2v-BERT, codec, CAMPPlus and mel.

use std::path::Path;

use candle_core::{Device, Tensor};

use super::audio_in::{prepare_audio, prepare_wav};
use super::campplus::CampPlus;
use super::fbank::seamless_m4t_features;
use super::mel22k::mel_spectrogram;
use super::s2mel::length_regulator::LengthRegulator;
use super::semantic_codec::SemanticCodec;
use super::w2v_bert::Wav2Vec2Bert;
use super::{Paths, engine_error};
use crate::error::AudioError;

/// Loaded conditioning models for one device; tensors use F32 and `[1, T, C]` layouts.
pub(crate) struct ConditioningModels {
    w2v_bert: Wav2Vec2Bert,
    semantic_codec: SemanticCodec,
    campplus: CampPlus,
    length_regulator: LengthRegulator,
    device: Device,
}

/// Cached values produced from a reference clip for IndexTTS conditioning.
pub(crate) struct ClipConditioning {
    /// Statistics-normalized w2v-BERT hidden state `[1, T, 1024]`.
    pub(crate) spk_cond_emb: Tensor,
    /// CAMPPlus timbre vector `[1, 192]`.
    pub(crate) style: Tensor,
    /// Reference mel spectrogram `[1, 80, M]`.
    pub(crate) ref_mel: Tensor,
    /// Length-regulated semantic prompt `[1, M, 512]`.
    pub(crate) prompt_condition: Tensor,
    /// Factorized codec indices `[1, T]` retained for parity diagnostics.
    pub(crate) codec_indices: Tensor,
    /// Quantized semantic reference `S_ref [1, T, 1024]` retained for parity diagnostics.
    pub(crate) s_ref: Tensor,
    /// SeamlessM4T input features `[1, T, 160]` retained for parity diagnostics.
    pub(crate) input_features: Tensor,
}

impl ConditioningModels {
    /// Loads the conditioning checkpoints and regulator on `device`.
    pub(crate) fn load(paths: &Paths, device: &Device) -> Result<Self, AudioError> {
        Ok(Self {
            w2v_bert: Wav2Vec2Bert::load(paths, device)?,
            semantic_codec: SemanticCodec::load(paths, device)?,
            campplus: CampPlus::load(paths, device)?,
            length_regulator: LengthRegulator::load(paths, device)?,
            device: device.clone(),
        })
    }
}

impl ClipConditioning {
    /// Computes all clip conditioning tensors from mono `[N]` audio at `source_rate`.
    pub(crate) fn compute(
        wav: &[f32],
        source_rate: u32,
        models: &ConditioningModels,
    ) -> Result<Self, AudioError> {
        let audio = prepare_audio(wav, source_rate)?;
        Self::compute_prepared(&audio.audio_22k, &audio.audio_16k, models)
    }

    /// Decodes and computes all conditioning tensors from a mono or stereo WAV path.
    pub(crate) fn compute_wav(wav: &Path, models: &ConditioningModels) -> Result<Self, AudioError> {
        let audio = prepare_wav(wav)?;
        Self::compute_prepared(&audio.audio_22k, &audio.audio_16k, models)
    }

    fn compute_prepared(
        audio_22k: &[f32],
        audio_16k: &[f32],
        models: &ConditioningModels,
    ) -> Result<Self, AudioError> {
        let seamless = seamless_m4t_features(audio_16k)?;
        let input_features = seamless
            .input_features
            .to_device(&models.device)
            .map_err(|error| engine_error("feature device", error))?;
        let w2v = models.w2v_bert.forward(&input_features)?;
        let codec = models.semantic_codec.quantize(&w2v.speaker_features)?;
        let style = models.campplus.encode(audio_16k)?;
        let ref_mel = mel_spectrogram(audio_22k)?
            .to_device(&models.device)
            .map_err(|error| engine_error("reference mel device", error))?;
        let mel_frames = ref_mel
            .dim(2)
            .map_err(|error| engine_error("reference mel shape", error))?;
        let prompt_condition = models.length_regulator.forward(&codec.s_ref, mel_frames)?;
        Ok(Self {
            spk_cond_emb: w2v.speaker_features,
            style,
            ref_mel,
            prompt_condition,
            codec_indices: codec.indices,
            s_ref: codec.s_ref,
            input_features,
        })
    }
}
