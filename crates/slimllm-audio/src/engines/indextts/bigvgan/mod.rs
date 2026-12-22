//! BigVGAN v2 F32 vocoder producing mono 22,050 Hz audio from `[1,80,T]` mel.

use candle_core::{DType, Device, Result as CandleResult, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, ConvTranspose1d, ConvTranspose1dConfig, Module, VarBuilder};

use super::weights::{fold_weight_norm, open_safetensors};
use super::{Paths, engine_error};
use crate::error::AudioError;

mod activation;
use activation::Activation1d;

#[cfg(test)]
mod real_tests;

const MEL_CHANNELS: usize = 80;
const UPSAMPLE_INITIAL_CHANNELS: usize = 1536;
const UPSAMPLE_RATES: [usize; 6] = [4, 4, 2, 2, 2, 2];
const UPSAMPLE_KERNELS: [usize; 6] = [8, 8, 4, 4, 4, 4];
const RESBLOCK_KERNELS: [usize; 3] = [3, 7, 11];
const RESBLOCK_DILATIONS: [usize; 3] = [1, 3, 5];
const RESBLOCKS_PER_STAGE: usize = RESBLOCK_KERNELS.len();
const HOP_SIZE: usize = 256;

/// BigVGAN v2 weights for F32 mel `[1,80,T]` to clamped audio `[1,1,T*256]`.
pub(super) struct BigVgan {
    conv_pre: Conv1d,
    upsamplers: Vec<ConvTranspose1d>,
    resblocks: Vec<AmpBlock1>,
    activation_post: Activation1d,
    conv_post: Conv1d,
}

impl BigVgan {
    /// Loads the converted BigVGAN generator and folds every convolution's weight norm.
    pub(super) fn load(paths: &Paths, device: &Device) -> Result<Self, AudioError> {
        let checkpoint = paths.bigvgan_weights();
        let vb = open_safetensors(&checkpoint, device)
            .map_err(|error| engine_error("BigVGAN weights", error))?
            .pp("generator");
        let conv_pre = load_weight_norm_conv1d(
            MEL_CHANNELS,
            UPSAMPLE_INITIAL_CHANNELS,
            7,
            1,
            3,
            true,
            vb.pp("conv_pre"),
        )
        .map_err(|error| engine_error("BigVGAN pre convolution", error))?;

        let upsamplers = (0..UPSAMPLE_RATES.len())
            .map(|stage| {
                let input_channels = UPSAMPLE_INITIAL_CHANNELS >> stage;
                let output_channels = UPSAMPLE_INITIAL_CHANNELS >> (stage + 1);
                let kernel = UPSAMPLE_KERNELS[stage];
                let stride = UPSAMPLE_RATES[stage];
                load_weight_norm_conv_transpose1d(
                    input_channels,
                    output_channels,
                    kernel,
                    stride,
                    (kernel - stride) / 2,
                    vb.pp("ups").pp(stage.to_string()).pp("0"),
                )
            })
            .collect::<CandleResult<Vec<_>>>()
            .map_err(|error| engine_error("BigVGAN upsample weights", error))?;

        let mut resblocks = Vec::with_capacity(UPSAMPLE_RATES.len() * RESBLOCKS_PER_STAGE);
        for stage in 0..UPSAMPLE_RATES.len() {
            let channels = UPSAMPLE_INITIAL_CHANNELS >> (stage + 1);
            for (kernel_index, &kernel) in RESBLOCK_KERNELS.iter().enumerate() {
                let index = stage * RESBLOCKS_PER_STAGE + kernel_index;
                resblocks.push(
                    AmpBlock1::load(channels, kernel, vb.pp("resblocks").pp(index.to_string()))
                        .map_err(|error| engine_error("BigVGAN residual block", error))?,
                );
            }
        }

        let final_channels = UPSAMPLE_INITIAL_CHANNELS >> UPSAMPLE_RATES.len();
        let activation_post = Activation1d::load(final_channels, true, vb.pp("activation_post"))
            .map_err(|error| engine_error("BigVGAN final activation", error))?;
        let conv_post =
            load_weight_norm_conv1d(final_channels, 1, 7, 1, 3, false, vb.pp("conv_post"))
                .map_err(|error| engine_error("BigVGAN post convolution", error))?;

        Ok(Self {
            conv_pre,
            upsamplers,
            resblocks,
            activation_post,
            conv_post,
        })
    }

    /// Synthesizes F32 mono audio `[1,1,T*256]` from F32 mel `[1,80,T]`.
    pub(super) fn forward(&self, mel: &Tensor) -> Result<Tensor, AudioError> {
        let (batch, channels, frames) = mel
            .dims3()
            .map_err(|error| engine_error("BigVGAN mel shape", error))?;
        if batch != 1 || channels != MEL_CHANNELS || frames == 0 || mel.dtype() != DType::F32 {
            return Err(AudioError::Engine(format!(
                "IndexTTS BigVGAN expects nonempty F32 mel [1,{MEL_CHANNELS},T], got {:?} {:?}",
                mel.dtype(),
                mel.dims()
            )));
        }

        let mut hidden = self
            .conv_pre
            .forward(mel)
            .map_err(|error| engine_error("BigVGAN pre convolution", error))?;
        for stage in 0..self.upsamplers.len() {
            hidden = self.upsamplers[stage]
                .forward(&hidden)
                .map_err(|error| engine_error("BigVGAN upsampling", error))?;
            let first = self.resblocks[stage * RESBLOCKS_PER_STAGE]
                .forward(&hidden)
                .map_err(|error| engine_error("BigVGAN residual block", error))?;
            let mut sum = first;
            for kernel_index in 1..RESBLOCKS_PER_STAGE {
                let block = &self.resblocks[stage * RESBLOCKS_PER_STAGE + kernel_index];
                let contribution = block
                    .forward(&hidden)
                    .map_err(|error| engine_error("BigVGAN residual block", error))?;
                sum = sum
                    .broadcast_add(&contribution)
                    .map_err(|error| engine_error("BigVGAN residual sum", error))?;
            }
            let divisor = Tensor::new(RESBLOCKS_PER_STAGE as f32, sum.device())
                .map_err(|error| engine_error("BigVGAN residual divisor", error))?;
            hidden = sum
                .broadcast_div(&divisor)
                .map_err(|error| engine_error("BigVGAN residual average", error))?;
        }
        hidden = self
            .activation_post
            .forward(&hidden)
            .map_err(|error| engine_error("BigVGAN final activation", error))?;
        let audio = self
            .conv_post
            .forward(&hidden)
            .and_then(|value| value.clamp(-1.0_f32, 1.0_f32))
            .map_err(|error| engine_error("BigVGAN output", error))?;
        let expected_samples = frames
            .checked_mul(HOP_SIZE)
            .ok_or_else(|| engine_error("BigVGAN output length", "sample count overflow"))?;
        if audio.dims() != [1, 1, expected_samples] {
            return Err(AudioError::Engine(format!(
                "IndexTTS BigVGAN expected [1,1,{expected_samples}] audio, got {:?}",
                audio.dims()
            )));
        }
        Ok(audio)
    }
}

struct AmpBlock1 {
    activations: Vec<Activation1d>,
    convs1: Vec<Conv1d>,
    convs2: Vec<Conv1d>,
}

impl AmpBlock1 {
    fn load(channels: usize, kernel: usize, vb: VarBuilder<'_>) -> CandleResult<Self> {
        let activations = (0..RESBLOCK_DILATIONS.len() * 2)
            .map(|index| {
                Activation1d::load(channels, true, vb.pp("activations").pp(index.to_string()))
            })
            .collect::<CandleResult<Vec<_>>>()?;
        let convs1 = RESBLOCK_DILATIONS
            .iter()
            .enumerate()
            .map(|(index, &dilation)| {
                let padding = (kernel - 1) * dilation / 2;
                load_weight_norm_conv1d(
                    channels,
                    channels,
                    kernel,
                    dilation,
                    padding,
                    true,
                    vb.pp("convs1").pp(index.to_string()),
                )
            })
            .collect::<CandleResult<Vec<_>>>()?;
        let convs2 = (0..RESBLOCK_DILATIONS.len())
            .map(|index| {
                load_weight_norm_conv1d(
                    channels,
                    channels,
                    kernel,
                    1,
                    (kernel - 1) / 2,
                    true,
                    vb.pp("convs2").pp(index.to_string()),
                )
            })
            .collect::<CandleResult<Vec<_>>>()?;
        Ok(Self {
            activations,
            convs1,
            convs2,
        })
    }

    /// Applies six alias-free SnakeBeta layers and three residual pairs on `[B,C,T]`.
    fn forward(&self, input: &Tensor) -> CandleResult<Tensor> {
        let mut hidden = input.clone();
        for index in 0..self.convs1.len() {
            let residual = hidden.clone();
            hidden = self.activations[index * 2].forward(&hidden)?;
            hidden = self.convs1[index].forward(&hidden)?;
            hidden = self.activations[index * 2 + 1].forward(&hidden)?;
            let update = self.convs2[index].forward(&hidden)?;
            hidden = update.broadcast_add(&residual)?;
        }
        Ok(hidden)
    }
}

fn load_weight_norm_conv1d(
    input_channels: usize,
    output_channels: usize,
    kernel: usize,
    dilation: usize,
    padding: usize,
    with_bias: bool,
    vb: VarBuilder<'_>,
) -> CandleResult<Conv1d> {
    let weight_v = vb.get((output_channels, input_channels, kernel), "weight_v")?;
    let weight_g = vb.get((output_channels, 1, 1), "weight_g")?;
    let weight = fold_weight_norm(&weight_v, &weight_g, 0)?;
    let bias = if with_bias {
        Some(vb.get(output_channels, "bias")?)
    } else {
        None
    };
    Ok(Conv1d::new(
        weight,
        bias,
        Conv1dConfig {
            padding,
            dilation,
            ..Default::default()
        },
    ))
}

fn load_weight_norm_conv_transpose1d(
    input_channels: usize,
    output_channels: usize,
    kernel: usize,
    stride: usize,
    padding: usize,
    vb: VarBuilder<'_>,
) -> CandleResult<ConvTranspose1d> {
    let weight_v = vb.get((input_channels, output_channels, kernel), "weight_v")?;
    let weight_g = vb.get((input_channels, 1, 1), "weight_g")?;
    let weight = fold_weight_norm(&weight_v, &weight_g, 0)?;
    let bias = vb.get(output_channels, "bias")?;
    Ok(ConvTranspose1d::new(
        weight,
        Some(bias),
        ConvTranspose1dConfig {
            padding,
            stride,
            ..Default::default()
        },
    ))
}
