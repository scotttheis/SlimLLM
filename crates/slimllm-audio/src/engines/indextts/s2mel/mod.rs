//! IndexTTS S2Mel projection, length regulation, and conditional flow generation.

mod cfm;
mod dit;
mod dit_block;
pub(super) mod length_regulator;
mod wavenet;

#[cfg(test)]
mod real_tests;

use candle_core::{DType, Device, Tensor};
use candle_nn::{Linear, Module};

use super::weights::open_safetensors;
use super::{Paths, engine_error};
use crate::error::AudioError;
use crate::traits::Cancel;

use cfm::Cfm;
use length_regulator::LengthRegulator;

const LATENT_WIDTH: usize = 1280;
const EMBEDDING_WIDTH: usize = 1024;
const MEL_CHANNELS: usize = 80;
const STYLE_WIDTH: usize = 192;
const CONDITION_WIDTH: usize = 512;

/// F32 IndexTTS S2Mel weights for GPT projection, regulator, DiT and guided CFM synthesis.
pub(crate) struct S2Mel {
    gpt_layer: Vec<Linear>,
    length_regulator: LengthRegulator,
    cfm: Cfm,
}

impl S2Mel {
    /// Loads F32 weights for GPT latent `[1,N,1280]`, mel `[1,80,T]`, and condition `[1,T,512]`.
    pub(crate) fn load(paths: &Paths, device: &Device) -> std::result::Result<Self, AudioError> {
        let builder = open_safetensors(&paths.s2mel_weights(), device)
            .map_err(|error| engine_error("S2Mel weights", error))?
            .pp("net");
        let gpt_layer = vec![
            candle_nn::linear(LATENT_WIDTH, 256, builder.pp("gpt_layer.0"))
                .map_err(|error| engine_error("S2Mel GPT layer 0", error))?,
            candle_nn::linear(256, 128, builder.pp("gpt_layer.1"))
                .map_err(|error| engine_error("S2Mel GPT layer 1", error))?,
            candle_nn::linear(128, EMBEDDING_WIDTH, builder.pp("gpt_layer.2"))
                .map_err(|error| engine_error("S2Mel GPT layer 2", error))?,
        ];
        let length_regulator = LengthRegulator::load_from_builder(builder.pp("length_regulator"))?;
        let cfm = Cfm::load(builder.pp("cfm")).map_err(|error| engine_error("S2Mel CFM", error))?;
        Ok(Self {
            gpt_layer,
            length_regulator,
            cfm,
        })
    }

    /// Projects GPT latent rows `[1,N,1280]` through three linear layers to `[1,N,1024]`.
    pub(crate) fn gpt_layer(&self, latent: &Tensor) -> std::result::Result<Tensor, AudioError> {
        let (batch, frames, width) = latent
            .dims3()
            .map_err(|error| engine_error("S2Mel GPT latent shape", error))?;
        if batch != 1 || frames == 0 || width != LATENT_WIDTH {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel gpt_layer expects [1,N>0,{LATENT_WIDTH}], got {:?}",
                latent.dims()
            )));
        }
        require_f32(latent, "GPT latent")?;
        let mut projected = latent.clone();
        for layer in &self.gpt_layer {
            projected = layer
                .forward(&projected)
                .map_err(|error| engine_error("S2Mel GPT projection", error))?;
        }
        Ok(projected)
    }

    /// Builds and generates mel from codes `[1,N]`, latent `[1,N,1280]`, VQ `[1,1024,N]`, prompt condition `[1,P,512]`, reference mel `[1,80,P]`, style `[1,192]`, and noise `[1,80,P+L]`; returns `[1,80,L]`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn generate_mel(
        &self,
        codes: &Tensor,
        gpt_latent: &Tensor,
        vq2emb: &Tensor,
        prompt_condition: &Tensor,
        ref_mel: &Tensor,
        style: &Tensor,
        noise: &Tensor,
        cancel: &Cancel,
    ) -> std::result::Result<Tensor, AudioError> {
        let (batch, code_frames) = codes
            .dims2()
            .map_err(|error| engine_error("S2Mel code shape", error))?;
        if batch != 1 || code_frames == 0 || codes.dtype() != DType::I64 {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel codes must be I64 `[1,N>0]`, got {:?} {:?}",
                codes.dtype(),
                codes.dims()
            )));
        }
        let (latent_batch, latent_frames, latent_width) = gpt_latent
            .dims3()
            .map_err(|error| engine_error("S2Mel GPT latent shape", error))?;
        if (latent_batch, latent_frames, latent_width) != (1, code_frames, LATENT_WIDTH) {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel latent must be [1,{code_frames},{LATENT_WIDTH}], got {:?}",
                gpt_latent.dims()
            )));
        }
        let (vq_batch, vq_width, vq_frames) = vq2emb
            .dims3()
            .map_err(|error| engine_error("S2Mel VQ embedding shape", error))?;
        if (vq_batch, vq_width, vq_frames) != (1, EMBEDDING_WIDTH, code_frames) {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel VQ embedding must be [1,{EMBEDDING_WIDTH},{code_frames}], got {:?}",
                vq2emb.dims()
            )));
        }
        let (prompt_batch, prompt_frames, prompt_width) = prompt_condition
            .dims3()
            .map_err(|error| engine_error("S2Mel prompt condition shape", error))?;
        if prompt_batch != 1 || prompt_frames == 0 || prompt_width != CONDITION_WIDTH {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel prompt condition must be [1,P>0,{CONDITION_WIDTH}], got {:?}",
                prompt_condition.dims()
            )));
        }
        let (mel_batch, mel_channels, mel_frames) = ref_mel
            .dims3()
            .map_err(|error| engine_error("S2Mel reference mel shape", error))?;
        if (mel_batch, mel_channels, mel_frames) != (1, MEL_CHANNELS, prompt_frames) {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel reference mel must be [1,{MEL_CHANNELS},{prompt_frames}], got {:?}",
                ref_mel.dims()
            )));
        }
        let (style_batch, style_width) = style
            .dims2()
            .map_err(|error| engine_error("S2Mel style shape", error))?;
        if (style_batch, style_width) != (1, STYLE_WIDTH) {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel style must be [1,{STYLE_WIDTH}], got {:?}",
                style.dims()
            )));
        }
        for (tensor, name) in [
            (gpt_latent, "GPT latent"),
            (vq2emb, "VQ embedding"),
            (prompt_condition, "prompt condition"),
            (ref_mel, "reference mel"),
            (style, "style"),
            (noise, "noise"),
        ] {
            require_f32(tensor, name)?;
        }

        let target_frames = (code_frames as f32 * 1.72_f32).floor() as usize;
        let total_frames = prompt_frames.saturating_add(target_frames);
        if target_frames == 0 || total_frames > 16_384 {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel total length is outside `[1,16384]`: {total_frames}"
            )));
        }
        if noise.dims() != [1, MEL_CHANNELS, total_frames] {
            return Err(AudioError::Engine(format!(
                "IndexTTS S2Mel noise must be [1,{MEL_CHANNELS},{total_frames}], got {:?}",
                noise.dims()
            )));
        }

        let latent = self.gpt_layer(gpt_latent)?;
        let vq_time_major = vq2emb
            .transpose(1, 2)
            .map_err(|error| engine_error("S2Mel VQ transpose", error))?;
        let s_infer = vq_time_major
            .broadcast_add(&latent)
            .map_err(|error| engine_error("S2Mel semantic sum", error))?;
        let condition = self.length_regulator.forward(&s_infer, target_frames)?;
        let mu = Tensor::cat(&[prompt_condition, &condition], 1)
            .map_err(|error| engine_error("S2Mel prompt and content condition", error))?;
        let full = self
            .cfm
            .solve(noise, ref_mel, &mu, style, cancel)
            .map_err(|error| engine_error("S2Mel CFM solve", error))?;
        full.narrow(2, prompt_frames, target_frames)
            .map_err(|error| engine_error("S2Mel prompt trim", error))
    }
}

fn require_f32(tensor: &Tensor, name: &str) -> std::result::Result<(), AudioError> {
    if tensor.dtype() == DType::F32 {
        Ok(())
    } else {
        Err(AudioError::Engine(format!(
            "IndexTTS S2Mel {name} must use F32, got {:?}",
            tensor.dtype()
        )))
    }
}
