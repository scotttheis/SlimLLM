//! SnakeBeta and ratio-two alias-free resampling for BigVGAN tensors `[B,C,T]`.

use candle_core::{DType, Result as CandleResult, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, ConvTranspose1d, ConvTranspose1dConfig, Module, VarBuilder};

const RESAMPLE_RATIO: usize = 2;
const ACTIVATION_EPSILON: f64 = 1e-9;

/// Anti-aliased SnakeBeta activation for F32 features `[B,C,T]`.
pub(super) struct Activation1d {
    upsample: UpSample1d,
    snake: SnakeBeta,
    downsample: DownSample1d,
}

impl Activation1d {
    /// Loads SnakeBeta parameters and stored anti-alias filters for `[B,C,T]` features.
    pub(super) fn load(channels: usize, logscale: bool, vb: VarBuilder<'_>) -> CandleResult<Self> {
        Ok(Self {
            upsample: UpSample1d::load(vb.pp("upsample"))?,
            snake: SnakeBeta::load(channels, logscale, vb.pp("act"))?,
            downsample: DownSample1d::load(vb.pp("downsample.lowpass"))?,
        })
    }

    /// Upsamples, applies SnakeBeta and downsamples F32 features `[B,C,T]`.
    pub(super) fn forward(&self, input: &Tensor) -> CandleResult<Tensor> {
        let upsampled = self.upsample.forward(input)?;
        let activated = self.snake.forward(&upsampled)?;
        self.downsample.forward(&activated)
    }
}

/// SnakeBeta parameters applied channel-wise to F32 features `[B,C,T]`.
pub(super) struct SnakeBeta {
    alpha: Tensor,
    beta: Tensor,
    logscale: bool,
}

impl SnakeBeta {
    fn load(channels: usize, logscale: bool, vb: VarBuilder<'_>) -> CandleResult<Self> {
        Ok(Self {
            alpha: vb.get(channels, "alpha")?,
            beta: vb.get(channels, "beta")?,
            logscale,
        })
    }

    /// Applies `x + sin(alpha*x)^2/(beta+1e-9)` to F32 features `[B,C,T]`.
    fn forward(&self, input: &Tensor) -> CandleResult<Tensor> {
        let (batch, channels, frames) = input.dims3()?;
        if input.dtype() != DType::F32 || batch == 0 || frames == 0 {
            candle_core::bail!("BigVGAN SnakeBeta expects nonempty F32 features [B,C,T]");
        }
        if self.alpha.dims1()? != channels || self.beta.dims1()? != channels {
            candle_core::bail!("BigVGAN SnakeBeta parameters do not match input channels");
        }

        let alpha = self.alpha.reshape((1, channels, 1))?;
        let beta = self.beta.reshape((1, channels, 1))?;
        let alpha = if self.logscale { alpha.exp()? } else { alpha };
        let beta = if self.logscale { beta.exp()? } else { beta };
        let sine = input.broadcast_mul(&alpha)?.sin()?;
        let inverse_beta = Tensor::ones((1, channels, 1), DType::F32, input.device())?
            .broadcast_div(&beta.affine(1.0, ACTIVATION_EPSILON)?)?;
        let periodic = sine.powf(2.0)?.broadcast_mul(&inverse_beta)?;
        input.broadcast_add(&periodic)
    }

    #[cfg(test)]
    fn new(alpha: Tensor, beta: Tensor, logscale: bool) -> Self {
        Self {
            alpha,
            beta,
            logscale,
        }
    }
}

struct UpSample1d {
    filter: Tensor,
}

impl UpSample1d {
    fn load(vb: VarBuilder<'_>) -> CandleResult<Self> {
        Ok(Self {
            filter: vb.get((1, 1, 12), "filter")?,
        })
    }

    fn forward(&self, input: &Tensor) -> CandleResult<Tensor> {
        let (batch, channels, frames) = input.dims3()?;
        validate_resampler_input(input, batch, channels, frames)?;
        let kernel = self.filter.dim(2)?;
        if kernel < RESAMPLE_RATIO {
            candle_core::bail!("BigVGAN upsample filter is too short");
        }
        let pad = kernel / RESAMPLE_RATIO - 1;
        let left = pad * RESAMPLE_RATIO + (kernel - RESAMPLE_RATIO) / 2;
        let right = pad * RESAMPLE_RATIO + (kernel - RESAMPLE_RATIO).div_ceil(2);
        let padded = replicate_pad_1d(input, pad, pad)?.contiguous()?;
        let batch_channels = batch.checked_mul(channels).ok_or_else(|| {
            candle_core::Error::Msg("BigVGAN upsample batch size overflow".into())
        })?;
        let padded_frames = padded.dim(2)?;
        let flattened = padded.reshape((batch_channels, 1, padded_frames))?;
        let convolution = ConvTranspose1d::new(
            self.filter.clone(),
            None,
            ConvTranspose1dConfig {
                stride: RESAMPLE_RATIO,
                ..Default::default()
            },
        );
        let upsampled = convolution
            .forward(&flattened)?
            .affine(RESAMPLE_RATIO as f64, 0.0)?;
        let full_frames = upsampled.dim(2)?;
        let crop = left
            .checked_add(right)
            .ok_or_else(|| candle_core::Error::Msg("BigVGAN upsample crop overflow".into()))?;
        let cropped_frames = full_frames.checked_sub(crop).ok_or_else(|| {
            candle_core::Error::Msg("BigVGAN upsample crop exceeds output".into())
        })?;
        if cropped_frames != frames * RESAMPLE_RATIO {
            candle_core::bail!(
                "BigVGAN upsample expected {} frames after crop, got {cropped_frames}",
                frames * RESAMPLE_RATIO
            );
        }
        upsampled
            .narrow(2, left, cropped_frames)?
            .reshape((batch, channels, cropped_frames))
    }
}

struct DownSample1d {
    filter: Tensor,
    stride: usize,
}

impl DownSample1d {
    fn load(vb: VarBuilder<'_>) -> CandleResult<Self> {
        Ok(Self {
            filter: vb.get((1, 1, 12), "filter")?,
            stride: RESAMPLE_RATIO,
        })
    }

    fn forward(&self, input: &Tensor) -> CandleResult<Tensor> {
        let (batch, channels, frames) = input.dims3()?;
        validate_resampler_input(input, batch, channels, frames)?;
        let kernel = self.filter.dim(2)?;
        if self.stride == 0 || kernel == 0 {
            candle_core::bail!("BigVGAN downsample stride and filter must be nonzero");
        }
        let left = kernel / 2 - usize::from(kernel % 2 == 0);
        let right = kernel / 2;
        let padded = replicate_pad_1d(input, left, right)?.contiguous()?;
        let batch_channels = batch.checked_mul(channels).ok_or_else(|| {
            candle_core::Error::Msg("BigVGAN downsample batch size overflow".into())
        })?;
        let padded_frames = padded.dim(2)?;
        let flattened = padded.reshape((batch_channels, 1, padded_frames))?;
        Conv1d::new(
            self.filter.clone(),
            None,
            Conv1dConfig {
                stride: self.stride,
                ..Default::default()
            },
        )
        .forward(&flattened)?
        .reshape((batch, channels, frames.div_ceil(self.stride)))
    }
}

fn validate_resampler_input(
    input: &Tensor,
    batch: usize,
    channels: usize,
    frames: usize,
) -> CandleResult<()> {
    if input.dtype() != DType::F32 || batch == 0 || channels == 0 || frames == 0 {
        candle_core::bail!("BigVGAN anti-alias resampling expects nonempty F32 [B,C,T]");
    }
    Ok(())
}

/// Pads `[B,C,T]` by repeating its first and last sample along the time axis.
pub(super) fn replicate_pad_1d(input: &Tensor, left: usize, right: usize) -> CandleResult<Tensor> {
    let (batch, channels, frames) = input.dims3()?;
    if frames == 0 {
        candle_core::bail!("BigVGAN replicate padding needs at least one time sample");
    }
    if left == 0 && right == 0 {
        return Ok(input.clone());
    }
    let mut pieces = Vec::with_capacity(3);
    if left > 0 {
        pieces.push(
            input
                .narrow(2, 0, 1)?
                .broadcast_as((batch, channels, left))?,
        );
    }
    pieces.push(input.clone());
    if right > 0 {
        pieces.push(
            input
                .narrow(2, frames - 1, 1)?
                .broadcast_as((batch, channels, right))?,
        );
    }
    Tensor::cat(&pieces, 2)
}

#[cfg(test)]
#[path = "activation_tests.rs"]
mod tests;
