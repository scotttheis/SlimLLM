//! Mimi speech-tokenizer encoder for Qwen3-TTS reference clips.

use std::path::Path;

use candle_core::{DType, Device, Module, Shape, StreamingModule, Tensor};
use candle_nn::{VarBuilder, var_builder::SimpleBackend};
use candle_transformers::models::mimi::{
    conv::ConvDownsample1d, encodec::Config, quantization::SplitResidualVectorQuantizer,
    seanet::SeaNetEncoder, transformer::ProjectedTransformer,
};

use crate::error::AudioError;

/// Encodes mono 24 kHz reference samples `[N]` to codec IDs `[frames, 16]`.
pub struct ClipCodeEncoder {
    device: Device,
    encoder: SeaNetEncoder,
    transformer: ProjectedTransformer,
    downsample: ConvDownsample1d,
    quantizer: SplitResidualVectorQuantizer,
}

impl ClipCodeEncoder {
    /// Load the speech-tokenizer encoder weights from `speech_tokenizer_dir` onto `device` as F32.
    pub fn load(speech_tokenizer_dir: &Path, device: &Device) -> Result<Self, AudioError> {
        let weights = speech_tokenizer_dir.join("model.safetensors");
        if !weights.is_file() {
            return Err(AudioError::Engine(format!(
                "speech-tokenizer weights not found: {}",
                weights.display()
            )));
        }
        let config = Config::v0_1(Some(16));
        // SAFETY: Candle maps this safetensors checkpoint read-only and owns loaded F32 tensors.
        let weights =
            unsafe { VarBuilder::from_mmaped_safetensors(&[weights], DType::F32, device) }
                .map_err(encoder_error)?;
        let vb = weights.pp("encoder");

        let dim = config.seanet.dimension;
        let encoder =
            SeaNetEncoder::new(&config.seanet, vb.pp("encoder")).map_err(encoder_error)?;
        // Qwen's Transformers Mimi encoder uses split-half RoPE; Candle Mimi uses
        // interleaved RoPE. Reorder the learned Q/K projection rows so Candle's
        // interleaved rotation computes the same attention scores.
        let transformer_vb = VarBuilder::from_backend(
            Box::new(SplitHalfRotaryWeights {
                weights: weights.root(),
                num_heads: config.transformer.num_heads,
            }),
            DType::F32,
            device.clone(),
        )
        .pp("encoder")
        .pp("encoder_transformer");
        let transformer =
            ProjectedTransformer::new(dim, &[dim], &config.transformer, transformer_vb)
                .map_err(encoder_error)?;
        let encoder_frame_rate =
            config.sample_rate / config.seanet.ratios.iter().product::<usize>() as f64;
        let downsample_stride = (encoder_frame_rate / config.frame_rate) as usize;
        if downsample_stride == 0 {
            return Err(AudioError::Engine(
                "speech-tokenizer encoder has an invalid downsample stride".into(),
            ));
        }
        let downsample =
            ConvDownsample1d::new(downsample_stride, dim, true, true, vb.pp("downsample"))
                .map_err(encoder_error)?;
        let quantizer = SplitResidualVectorQuantizer::new(
            config.quantizer_dim,
            Some(dim),
            Some(dim),
            config.quantizer_n_q,
            config.quantizer_bins,
            vb.pp("quantizer"),
        )
        .map_err(encoder_error)?;

        Ok(Self {
            device: device.clone(),
            encoder,
            transformer,
            downsample,
            quantizer,
        })
    }

    /// Encode mono 24 kHz samples `[N]` to frame-major codec IDs `[ceil(N / 1920), 16]`.
    pub fn encode(&mut self, samples_24k: &[f32]) -> Result<Vec<[u32; 16]>, AudioError> {
        if samples_24k.is_empty() {
            return Err(AudioError::Engine(
                "cannot encode an empty speech-tokenizer clip".into(),
            ));
        }
        let target_frames = samples_24k.len().div_ceil(1920);
        let encoded = self.encode_inner(samples_24k).map_err(encoder_error)?;
        if encoded.len() < target_frames {
            return Err(AudioError::Engine(format!(
                "speech-tokenizer produced {} frames; expected at least {target_frames}",
                encoded.len()
            )));
        }
        Ok(encoded.into_iter().take(target_frames).collect())
    }

    fn encode_inner(&mut self, samples_24k: &[f32]) -> candle_core::Result<Vec<[u32; 16]>> {
        let samples = Tensor::from_vec(
            samples_24k.to_vec(),
            (1, 1, samples_24k.len()),
            &self.device,
        )?;
        let encoded = self.encoder.forward(&samples)?;
        self.transformer.reset_state();
        let encoded = self.transformer.forward(&encoded)?;
        let encoded = encoded
            .first()
            .ok_or_else(|| candle_core::Error::Msg("Mimi encoder returned no outputs".into()))?;
        let encoded = encoded.apply(&self.downsample)?;
        let codes = self.quantizer.encode(&encoded)?;
        let (batch, groups, _frames) = codes.dims3()?;
        if batch != 1 || groups != 16 {
            return Err(candle_core::Error::Msg(format!(
                "Mimi quantizer returned shape [batch={batch}, groups={groups}, frames]"
            )));
        }
        let codes = codes
            .squeeze(0)?
            .transpose(0, 1)?
            .contiguous()?
            .to_vec2::<u32>()?;
        codes
            .into_iter()
            .map(|row| {
                if row.len() != 16 {
                    return Err(candle_core::Error::Msg(format!(
                        "Mimi quantizer returned a row with {} groups",
                        row.len()
                    )));
                }
                let mut frame = [0_u32; 16];
                frame.copy_from_slice(&row);
                Ok(frame)
            })
            .collect::<candle_core::Result<Vec<_>>>()
    }
}

struct SplitHalfRotaryWeights<'a> {
    weights: VarBuilder<'a>,
    num_heads: usize,
}

impl SimpleBackend for SplitHalfRotaryWeights<'_> {
    fn get(
        &self,
        shape: Shape,
        name: &str,
        _init: candle_nn::Init,
        dtype: DType,
        _device: &Device,
    ) -> candle_core::Result<Tensor> {
        let tensor = self.get_unchecked(name, dtype, self.weights.device())?;
        if tensor.dims() != shape.dims() {
            return Err(candle_core::Error::Msg(format!(
                "checkpoint tensor {name} has shape {:?}; expected {shape:?}",
                tensor.dims()
            )));
        }
        Ok(tensor)
    }

    fn get_unchecked(
        &self,
        name: &str,
        dtype: DType,
        _device: &Device,
    ) -> candle_core::Result<Tensor> {
        let tensor = self.weights.get_unchecked_dtype(name, dtype)?;
        if is_query_or_key_projection(name) {
            interleave_rotary_rows(&tensor, self.num_heads)
        } else {
            Ok(tensor)
        }
    }

    fn contains_tensor(&self, name: &str) -> bool {
        self.weights.contains_tensor(name)
    }
}

fn is_query_or_key_projection(name: &str) -> bool {
    let projection = name.contains(".self_attn.q_proj.") || name.contains(".self_attn.k_proj.");
    let parameter = name.ends_with(".weight") || name.ends_with(".bias");
    projection && parameter
}

fn interleave_rotary_rows(tensor: &Tensor, num_heads: usize) -> candle_core::Result<Tensor> {
    if tensor.dims().is_empty() || num_heads == 0 {
        return Err(candle_core::Error::Msg(format!(
            "invalid rotary projection shape {:?} with {num_heads} heads",
            tensor.dims()
        )));
    }
    let rows = tensor.dims()[0];
    if !rows.is_multiple_of(num_heads) || !(rows / num_heads).is_multiple_of(2) {
        return Err(candle_core::Error::Msg(format!(
            "rotary projection shape {:?} is not divisible into {num_heads} even heads",
            tensor.dims()
        )));
    }
    let head_dim = rows / num_heads;
    let mut order = Vec::with_capacity(rows);
    for head in 0..num_heads {
        let offset = head * head_dim;
        for index in 0..head_dim / 2 {
            order.push((offset + index) as u32);
            order.push((offset + index + head_dim / 2) as u32);
        }
    }
    let indices = Tensor::new(order.as_slice(), tensor.device())?;
    tensor.index_select(&indices, 0)
}

fn encoder_error(error: candle_core::Error) -> AudioError {
    AudioError::Engine(format!("clip-code encoder: {error}"))
}

#[cfg(test)]
#[path = "codec_encoder_tests.rs"]
mod tests;
