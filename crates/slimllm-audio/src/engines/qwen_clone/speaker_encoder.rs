//! ECAPA-TDNN speaker embeddings for Qwen3-TTS Base.

use std::path::Path;

use candle_core::{DType, Device, Result, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, Module, VarBuilder};
use serde::Deserialize;

use crate::error::AudioError;

/// Converts mono 24 kHz audio `[N]` to a speaker vector `[enc_dim]`.
pub struct SpeakerEncoder {
    device: Device,
    first: Tdnn,
    residual: Vec<SeRes2Net>,
    mfa: Tdnn,
    asp: AttentivePool,
    fc: SameConv,
}

#[derive(Deserialize)]
struct Config {
    speaker_encoder_config: EncoderConfig,
}

#[derive(Deserialize)]
struct EncoderConfig {
    enc_dim: usize,
}

impl SpeakerEncoder {
    /// Loads F32 weights on `device` to map mel `[1, 128, T]` to `[enc_dim]`.
    pub fn load(model_dir: &Path, device: &Device) -> std::result::Result<Self, AudioError> {
        let config: Config =
            serde_json::from_reader(std::fs::File::open(model_dir.join("config.json"))?)
                .map_err(|error| AudioError::Engine(format!("speaker encoder config: {error}")))?;
        let enc_dim = config.speaker_encoder_config.enc_dim;
        if enc_dim == 0 {
            return Err(AudioError::Engine(
                "speaker encoder enc_dim must be positive".into(),
            ));
        }
        Self::load_weights(model_dir, device, enc_dim).map_err(encoder_error)
    }

    /// Encodes mono 24 kHz samples `[N]` as a speaker vector `[enc_dim]`.
    pub fn encode(&self, samples: &[f32]) -> std::result::Result<Vec<f32>, AudioError> {
        let mel = super::mel::speaker_mel(samples)?;
        let encode = || -> Result<Vec<f32>> {
            let x = mel.transpose(1, 2)?.to_device(&self.device)?.contiguous()?;
            let mut x = self.first.forward(&x)?;
            let mut outputs = Vec::with_capacity(3);
            for block in &self.residual {
                x = block.forward(&x)?;
                outputs.push(x.clone());
            }
            let x = self.mfa.forward(&Tensor::cat(&outputs, 1)?)?;
            self.fc
                .forward(&self.asp.forward(&x)?)?
                .flatten_all()?
                .to_device(&Device::Cpu)?
                .to_vec1()
        };
        encode().map_err(encoder_error)
    }

    fn load_weights(model_dir: &Path, device: &Device, enc_dim: usize) -> Result<Self> {
        // SAFETY: Candle maps this safetensors checkpoint read-only. No code here
        // modifies the file, and all loaded weights are converted to owned F32 tensors.
        let vb = unsafe {
            VarBuilder::from_mmaped_safetensors(
                &[model_dir.join("model.safetensors")],
                DType::F32,
                device,
            )?
        }
        .pp("speaker_encoder");
        let residual = (1..=3)
            .map(|index| SeRes2Net::load(index + 1, vb.pp(format!("blocks.{index}"))))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            device: device.clone(),
            first: Tdnn::load(128, 512, 5, 1, vb.pp("blocks.0"))?,
            residual,
            mfa: Tdnn::load(1536, 1536, 1, 1, vb.pp("mfa"))?,
            asp: AttentivePool {
                tdnn: Tdnn::load(4608, 128, 1, 1, vb.pp("asp.tdnn"))?,
                conv: SameConv::load(128, 1536, 1, 1, vb.pp("asp.conv"))?,
            },
            fc: SameConv::load(3072, enc_dim, 1, 1, vb.pp("fc"))?,
        })
    }
}

fn encoder_error(error: candle_core::Error) -> AudioError {
    AudioError::Engine(format!("speaker encoder: {error}"))
}

struct SameConv(Conv1d);
struct Tdnn(SameConv);
struct Res2Net {
    blocks: Vec<Tdnn>,
}

fn reflect_pad_time(x: &Tensor, left: usize, right: usize) -> Result<Tensor> {
    let (_, _, time) = x.dims3()?;
    if left >= time || right >= time {
        candle_core::bail!("reflect padding ({left}, {right}) needs more than {time} frames");
    }
    if left == 0 && right == 0 {
        return Ok(x.clone());
    }
    let mut parts = Vec::with_capacity(3);
    if left > 0 {
        parts.push(x.narrow(2, 1, left)?.contiguous()?.flip(&[2])?);
    }
    parts.push(x.clone());
    if right > 0 {
        parts.push(
            x.narrow(2, time - right - 1, right)?
                .contiguous()?
                .flip(&[2])?,
        );
    }
    Tensor::cat(&parts, 2)
}

impl SameConv {
    fn load(
        input: usize,
        output: usize,
        kernel: usize,
        dilation: usize,
        vb: VarBuilder<'_>,
    ) -> Result<Self> {
        let config = Conv1dConfig {
            dilation,
            ..Default::default()
        };
        Ok(Self(candle_nn::conv1d(input, output, kernel, config, vb)?))
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let total = self.0.config().dilation * (self.0.weight().dim(2)? - 1);
        self.0
            .forward(&reflect_pad_time(x, total / 2, total - total / 2)?)
    }
}

impl Tdnn {
    fn load(
        input: usize,
        output: usize,
        kernel: usize,
        dilation: usize,
        vb: VarBuilder<'_>,
    ) -> Result<Self> {
        Ok(Self(SameConv::load(
            input,
            output,
            kernel,
            dilation,
            vb.pp("conv"),
        )?))
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        self.0.forward(x)?.relu()
    }
}

impl Res2Net {
    fn load(dilation: usize, vb: VarBuilder<'_>) -> Result<Self> {
        let blocks = (0..7)
            .map(|index| Tdnn::load(64, 64, 3, dilation, vb.pp(format!("blocks.{index}"))))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self { blocks })
    }

    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let chunks = x.chunk(self.blocks.len() + 1, 1)?;
        let mut outputs = vec![chunks[0].clone()];
        for (index, block) in self.blocks.iter().enumerate() {
            let input = if index == 0 {
                chunks[index + 1].clone()
            } else {
                (&chunks[index + 1] + &outputs[index])?
            };
            outputs.push(block.forward(&input)?);
        }
        Tensor::cat(&outputs, 1)
    }
}

struct SeRes2Net {
    tdnn1: Tdnn,
    res2net: Res2Net,
    tdnn2: Tdnn,
    se1: SameConv,
    se2: SameConv,
}

impl SeRes2Net {
    fn load(dilation: usize, vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            tdnn1: Tdnn::load(512, 512, 1, 1, vb.pp("tdnn1"))?,
            res2net: Res2Net::load(dilation, vb.pp("res2net_block"))?,
            tdnn2: Tdnn::load(512, 512, 1, 1, vb.pp("tdnn2"))?,
            se1: SameConv::load(512, 128, 1, 1, vb.pp("se_block.conv1"))?,
            se2: SameConv::load(128, 512, 1, 1, vb.pp("se_block.conv2"))?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let x = self.tdnn1.forward(input)?;
        let x = self.tdnn2.forward(&self.res2net.forward(&x)?)?;
        let gate = self.se1.forward(&x.mean_keepdim(2)?)?.relu()?;
        let gate = candle_nn::ops::sigmoid(&self.se2.forward(&gate)?)?;
        x.broadcast_mul(&gate)? + input
    }
}

struct AttentivePool {
    tdnn: Tdnn,
    conv: SameConv,
}

impl AttentivePool {
    fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let (batch, _, time) = x.dims3()?;
        let uniform = Tensor::ones((batch, 1, time), DType::F32, x.device())?
            .affine(1.0 / time as f64, 0.0)?;
        let (mean, std) = statistics(x, &uniform)?;
        let context = Tensor::cat(
            &[
                x,
                &mean.broadcast_as(x.shape())?,
                &std.broadcast_as(x.shape())?,
            ],
            1,
        )?;
        let attention = self.conv.forward(&self.tdnn.forward(&context)?.tanh()?)?;
        let weights = candle_nn::ops::softmax(&attention, 2)?;
        let (mean, std) = statistics(x, &weights)?;
        Tensor::cat(&[mean, std], 1)
    }
}

fn statistics(x: &Tensor, weights: &Tensor) -> Result<(Tensor, Tensor)> {
    let mean = x.broadcast_mul(weights)?.sum_keepdim(2)?;
    let variance = x
        .broadcast_sub(&mean)?
        .sqr()?
        .broadcast_mul(weights)?
        .sum_keepdim(2)?;
    Ok((mean, variance.clamp(1e-12, f32::INFINITY)?.sqrt()?))
}

#[cfg(test)]
#[path = "speaker_encoder_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "speaker_encoder_parity_tests.rs"]
mod parity_tests;
