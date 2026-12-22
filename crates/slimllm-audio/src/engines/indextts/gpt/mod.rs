//! UnifiedVoice speaker/emotion conditioning, GPT-2 decoding and latent pass.

mod beam;
mod conformer;
mod decoder;
mod decoder_layers;
mod generate;
mod perceiver;
mod sampling;

#[cfg(test)]
mod real_tests;

use candle_core::{DType, Device, Tensor};

use super::{Paths, engine_error, weights::open_safetensors_with_dtype};
use crate::error::AudioError;
use crate::traits::Cancel;

use decoder::GptDecoder;
pub(super) use generate::{GenerationOutput, SamplingOptions};
use perceiver::UnifiedVoiceConditioner;

/// UnifiedVoice GPT weights for speaker latents `[1, 32, 1280]`, emotion `[1, 1280]`, and codes.
pub(super) struct UnifiedVoiceGpt {
    conditioner: UnifiedVoiceConditioner,
    decoder: GptDecoder,
}

impl UnifiedVoiceGpt {
    /// Loads conditioning weights in F32 and the decoder in F16 on CUDA or F32 on CPU.
    pub(super) fn load(paths: &Paths, device: &Device) -> std::result::Result<Self, AudioError> {
        let weights_path = paths.gpt_weights();
        let condition_vb = open_safetensors_with_dtype(&weights_path, device, DType::F32)?;
        let decoder_dtype = if device.is_cuda() {
            DType::F16
        } else {
            DType::F32
        };
        let decoder_vb = open_safetensors_with_dtype(&weights_path, device, decoder_dtype)?;
        let conditioner = UnifiedVoiceConditioner::load(condition_vb)
            .map_err(|error| engine_error("GPT conditioning", error))?;
        let decoder = GptDecoder::load(decoder_vb, decoder_dtype)
            .map_err(|error| engine_error("GPT decoder", error))?;
        Ok(Self {
            conditioner,
            decoder,
        })
    }

    /// Computes speaker latents `[1, 32, 1280]` and emovec `[1, 1280]` from features `[1, T, 1024]`.
    pub(super) fn condition(
        &self,
        speech_features: &Tensor,
    ) -> std::result::Result<(Tensor, Tensor), AudioError> {
        let speaker_latents = self
            .conditioner
            .speaker_latents(speech_features)
            .map_err(|error| engine_error("speaker conditioning", error))?;
        let emovec = self
            .conditioner
            .emotion_vector(speech_features)
            .map_err(|error| engine_error("emotion conditioning", error))?;
        Ok((speaker_latents, emovec))
    }

    /// Generates mel ids `[1, T]` from speaker latents `[1, 32, 1280]`, emovec `[1, 1280]`, and text ids.
    pub(super) fn generate(
        &self,
        speaker_latents: &Tensor,
        emovec: &Tensor,
        text_ids: &[u32],
        options: &SamplingOptions,
        cancel: &Cancel,
    ) -> std::result::Result<GenerationOutput, AudioError> {
        let prepared = self
            .decoder
            .prepare_inputs(speaker_latents, emovec, text_ids)
            .map_err(|error| engine_error("GPT input preparation", error))?;
        generate::generate(&self.decoder, &prepared, options, cancel)
            .map_err(|error| engine_error("GPT generation", error))
    }

    /// Runs the non-sampling latent pass, returning `[1, N, 1280]` rows from codes `[1, N+1]`.
    pub(super) fn latent_pass(
        &self,
        speaker_latents: &Tensor,
        emovec: &Tensor,
        text_ids: &[u32],
        codes_without_stop: &[u32],
    ) -> std::result::Result<Tensor, AudioError> {
        self.decoder
            .latent_pass(speaker_latents, emovec, text_ids, codes_without_stop)
            .map_err(|error| engine_error("GPT latent pass", error))
    }
}
