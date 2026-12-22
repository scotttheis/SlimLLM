//! CAMPPlus frequency-channel mapping layers for fbank `[1, T, 80]`.

use candle_core::{Result, Tensor};
use candle_nn::{Conv2d, Conv2dConfig, Module, VarBuilder};

const BN_EPS: f64 = 1e-5;

/// Frequency-channel module mapping fbank `[1, T, 80]` to features `[1, 320, T]`.
pub(crate) struct Fcm {
    first: Conv2dBlock,
    stage1: Vec<ResidualBlock>,
    stage2: Vec<ResidualBlock>,
    last: Conv2dBlock,
}

struct BatchNorm2d {
    weight: Tensor,
    bias: Tensor,
    mean: Tensor,
    variance: Tensor,
}

struct Conv2dBlock {
    convolution: Conv2d,
    normalization: BatchNorm2d,
}

struct ResidualBlock {
    first: Conv2dBlock,
    second: Conv2dBlock,
    shortcut: Option<Conv2dBlock>,
    downsample_frequency: bool,
}

impl BatchNorm2d {
    fn load(channels: usize, vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            weight: vb.get(channels, "weight")?,
            bias: vb.get(channels, "bias")?,
            mean: vb.get(channels, "running_mean")?,
            variance: vb.get(channels, "running_var")?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let channels = input.dim(1)?;
        let mean = self.mean.reshape((1, channels, 1, 1))?;
        let denominator = (&self.variance + BN_EPS)?
            .sqrt()?
            .reshape((1, channels, 1, 1))?;
        input
            .broadcast_sub(&mean)?
            .broadcast_div(&denominator)?
            .broadcast_mul(&self.weight.reshape((1, channels, 1, 1))?)?
            .broadcast_add(&self.bias.reshape((1, channels, 1, 1))?)
    }
}

impl Fcm {
    /// Loads the frequency-channel module that maps `[1, T, 80]` to `[1, 320, T]`.
    pub(crate) fn load(vb: VarBuilder<'_>) -> Result<Self> {
        let first = Conv2dBlock::load(1, 32, 3, 1, vb.pp("conv1"), vb.pp("bn1"))?;
        let stage1 = (0..2)
            .map(|index| ResidualBlock::load(index == 0, vb.pp("layer1").pp(index.to_string())))
            .collect::<Result<Vec<_>>>()?;
        let stage2 = (0..2)
            .map(|index| ResidualBlock::load(index == 0, vb.pp("layer2").pp(index.to_string())))
            .collect::<Result<Vec<_>>>()?;
        let last = Conv2dBlock::load(32, 32, 3, 1, vb.pp("conv2"), vb.pp("bn2"))?;
        Ok(Self {
            first,
            stage1,
            stage2,
            last,
        })
    }

    /// Maps fbank `[1, T, 80]` to the FCM feature sequence `[1, 320, T]`.
    pub(crate) fn forward(&self, fbank: &Tensor) -> Result<Tensor> {
        let (batch, frames, bins) = fbank.dims3()?;
        if bins != 80 {
            candle_core::bail!("CAMPPlus FCM expects 80 mel bins, got {bins}");
        }
        let mut hidden = self
            .first
            .forward(&fbank.transpose(1, 2)?.unsqueeze(1)?, false)?;
        hidden = hidden.relu()?;
        for block in &self.stage1 {
            hidden = block.forward(&hidden)?;
        }
        for block in &self.stage2 {
            hidden = block.forward(&hidden)?;
        }
        hidden = self.last.forward(&hidden, true)?.relu()?;
        let frequency = hidden.dim(2)?;
        hidden.reshape((batch, 32 * frequency, frames))
    }
}

impl Conv2dBlock {
    fn load(
        input: usize,
        output: usize,
        kernel: usize,
        padding: usize,
        conv_vb: VarBuilder<'_>,
        norm_vb: VarBuilder<'_>,
    ) -> Result<Self> {
        let weight = conv_vb.get((output, input, kernel, kernel), "weight")?;
        Ok(Self {
            convolution: Conv2d::new(
                weight,
                None,
                Conv2dConfig {
                    padding,
                    ..Default::default()
                },
            ),
            normalization: BatchNorm2d::load(output, norm_vb)?,
        })
    }

    fn forward(&self, input: &Tensor, downsample_frequency: bool) -> Result<Tensor> {
        let hidden = self
            .normalization
            .forward(&self.convolution.forward(input)?)?;
        if downsample_frequency {
            downsample_frequency_axis(&hidden)
        } else {
            Ok(hidden)
        }
    }
}

impl ResidualBlock {
    fn load(downsample: bool, vb: VarBuilder<'_>) -> Result<Self> {
        let first = Conv2dBlock::load(32, 32, 3, 1, vb.pp("conv1"), vb.pp("bn1"))?;
        let second = Conv2dBlock::load(32, 32, 3, 1, vb.pp("conv2"), vb.pp("bn2"))?;
        let shortcut = if downsample {
            Some(Conv2dBlock::load(
                32,
                32,
                1,
                0,
                vb.pp("shortcut.0"),
                vb.pp("shortcut.1"),
            )?)
        } else {
            None
        };
        Ok(Self {
            first,
            second,
            shortcut,
            downsample_frequency: downsample,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let hidden = self
            .first
            .forward(input, self.downsample_frequency)?
            .relu()?;
        let hidden = self.second.forward(&hidden, false)?;
        let residual = match &self.shortcut {
            Some(shortcut) => shortcut.forward(input, true)?,
            None => input.clone(),
        };
        (hidden + residual)?.relu()
    }
}

fn downsample_frequency_axis(input: &Tensor) -> Result<Tensor> {
    let (batch, channels, frequency, time) = input.dims4()?;
    if frequency % 2 != 0 {
        candle_core::bail!("CAMPPlus frequency downsampling needs even height, got {frequency}");
    }
    input
        .reshape((batch, channels, frequency / 2, 2, time))?
        .narrow(3, 0, 1)?
        .squeeze(3)
}
