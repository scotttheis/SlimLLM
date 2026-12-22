//! CAMPPlus frozen normalization, FCM and context-aware dense layers.

use candle_core::{Result, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, Module, VarBuilder};

mod fcm;
/// Re-exports the FCM mapper from `[1, T, 80]` fbank to `[1, 320, T]` features.
pub(crate) use fcm::Fcm;

const BN_EPS: f64 = 1e-5;
const SEGMENT: usize = 100;

/// Frozen one-dimensional normalization for activations shaped `[B, C, T]`.
pub(crate) struct BatchNorm1d {
    weight: Option<Tensor>,
    bias: Option<Tensor>,
    mean: Tensor,
    variance: Tensor,
}

/// Convolution, frozen normalization, and ReLU mapping `[B, Cin, T]` to `[B, Cout, T']`.
pub(crate) struct ConvNormRelu {
    convolution: Conv1d,
    normalization: BatchNorm1d,
}

/// Pointwise transition layer mapping `[B, Cin, T]` to `[B, Cout, T]`.
pub(crate) struct Transit {
    normalization: BatchNorm1d,
    convolution: Conv1d,
}

/// CAMPPlus dense block mapping `[B, C, T]` to `[B, C + layers * growth, T]`.
pub(crate) struct CamDenseBlock {
    layers: Vec<CamDenseLayer>,
}

struct CamDenseLayer {
    norm_in: BatchNorm1d,
    bottleneck: Conv1d,
    norm_bottleneck: BatchNorm1d,
    local: Conv1d,
    context_in: Conv1d,
    context_out: Conv1d,
}

impl BatchNorm1d {
    /// Loads frozen normalization parameters for activations shaped `[B, C, T]`.
    pub(crate) fn load(channels: usize, affine: bool, vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            weight: if affine {
                Some(vb.get(channels, "weight")?)
            } else {
                None
            },
            bias: if affine {
                Some(vb.get(channels, "bias")?)
            } else {
                None
            },
            mean: vb.get(channels, "running_mean")?,
            variance: vb.get(channels, "running_var")?,
        })
    }

    /// Normalizes activations shaped `[B, C, T]` and returns `[B, C, T]`.
    pub(crate) fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let shape = input.dims();
        if shape.len() != 3 {
            candle_core::bail!("CAMPPlus BatchNorm1d expects [B,C,T], got {shape:?}");
        }
        let channels = shape[1];
        let mean = self.mean.reshape((1, channels, 1))?;
        let denominator = (&self.variance + BN_EPS)?
            .sqrt()?
            .reshape((1, channels, 1))?;
        let normalized = input.broadcast_sub(&mean)?.broadcast_div(&denominator)?;
        match (&self.weight, &self.bias) {
            (Some(weight), Some(bias)) => normalized
                .broadcast_mul(&weight.reshape((1, channels, 1))?)?
                .broadcast_add(&bias.reshape((1, channels, 1))?),
            _ => Ok(normalized),
        }
    }
}

impl ConvNormRelu {
    /// Loads a convolution and frozen normalization mapping `[B, input, T]` to `[B, output, T']`.
    pub(crate) fn load(
        input: usize,
        output: usize,
        kernel: usize,
        stride: usize,
        padding: usize,
        dilation: usize,
        vb: VarBuilder<'_>,
    ) -> Result<Self> {
        Ok(Self {
            convolution: candle_nn::conv1d_no_bias(
                input,
                output,
                kernel,
                Conv1dConfig {
                    stride,
                    padding,
                    dilation,
                    ..Default::default()
                },
                vb.pp("linear"),
            )?,
            normalization: BatchNorm1d::load(output, true, vb.pp("nonlinear.batchnorm"))?,
        })
    }

    /// Applies convolution, normalization, and ReLU to `[B, Cin, T]`, returning `[B, Cout, T']`.
    pub(crate) fn forward(&self, input: &Tensor) -> Result<Tensor> {
        self.normalization
            .forward(&self.convolution.forward(input)?)?
            .relu()
    }
}

impl Transit {
    /// Loads a pointwise transition mapping `[B, input, T]` to `[B, output, T]`.
    pub(crate) fn load(input: usize, output: usize, vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            normalization: BatchNorm1d::load(input, true, vb.pp("nonlinear.batchnorm"))?,
            convolution: candle_nn::conv1d_no_bias(
                input,
                output,
                1,
                Conv1dConfig::default(),
                vb.pp("linear"),
            )?,
        })
    }

    /// Applies normalization, ReLU, and a pointwise convolution to `[B, Cin, T]`.
    pub(crate) fn forward(&self, input: &Tensor) -> Result<Tensor> {
        self.convolution
            .forward(&self.normalization.forward(input)?.relu()?)
    }
}

impl CamDenseBlock {
    /// Loads a dense block mapping `[B, input, T]` to `[B, input + layers * growth, T]`.
    pub(crate) fn load(
        layers: usize,
        input: usize,
        growth: usize,
        bottleneck: usize,
        kernel: usize,
        dilation: usize,
        vb: VarBuilder<'_>,
    ) -> Result<Self> {
        let mut blocks = Vec::with_capacity(layers);
        for index in 0..layers {
            let layer = vb.pp(format!("tdnnd{}", index + 1));
            let current = input + index * growth;
            blocks.push(CamDenseLayer {
                norm_in: BatchNorm1d::load(current, true, layer.pp("nonlinear1.batchnorm"))?,
                bottleneck: candle_nn::conv1d_no_bias(
                    current,
                    bottleneck,
                    1,
                    Conv1dConfig::default(),
                    layer.pp("linear1"),
                )?,
                norm_bottleneck: BatchNorm1d::load(
                    bottleneck,
                    true,
                    layer.pp("nonlinear2.batchnorm"),
                )?,
                local: candle_nn::conv1d_no_bias(
                    bottleneck,
                    growth,
                    kernel,
                    Conv1dConfig {
                        padding: (kernel - 1) / 2 * dilation,
                        dilation,
                        ..Default::default()
                    },
                    layer.pp("cam_layer.linear_local"),
                )?,
                context_in: candle_nn::conv1d(
                    bottleneck,
                    bottleneck / 2,
                    1,
                    Conv1dConfig::default(),
                    layer.pp("cam_layer.linear1"),
                )?,
                context_out: candle_nn::conv1d(
                    bottleneck / 2,
                    growth,
                    1,
                    Conv1dConfig::default(),
                    layer.pp("cam_layer.linear2"),
                )?,
            });
        }
        Ok(Self { layers: blocks })
    }

    /// Applies the dense block, concatenating features into `[B, C + layers * growth, T]`.
    pub(crate) fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let mut hidden = input.clone();
        for layer in &self.layers {
            let update = layer.forward(&hidden)?;
            hidden = Tensor::cat(&[&hidden, &update], 1)?;
        }
        Ok(hidden)
    }
}

impl CamDenseLayer {
    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let hidden = self.norm_in.forward(input)?.relu()?;
        let hidden = self.bottleneck.forward(&hidden)?;
        let hidden = self.norm_bottleneck.forward(&hidden)?.relu()?;
        let local = self.local.forward(&hidden)?;
        let segment_context = segment_average(&hidden)?;
        let context = hidden.mean_keepdim(2)?.broadcast_add(&segment_context)?;
        let mask = self
            .context_out
            .forward(&self.context_in.forward(&context)?.relu()?)?;
        local.broadcast_mul(&candle_nn::ops::sigmoid(&mask)?)
    }
}

fn segment_average(input: &Tensor) -> Result<Tensor> {
    let (batch, channels, frames) = input.dims3()?;
    let mut segments = Vec::with_capacity(frames.div_ceil(SEGMENT));
    for start in (0..frames).step_by(SEGMENT) {
        let length = (frames - start).min(SEGMENT);
        let average = input.narrow(2, start, length)?.mean_keepdim(2)?;
        segments.push(average.broadcast_as((batch, channels, SEGMENT))?);
    }
    Tensor::cat(&segments, 2)?.narrow(2, 0, frames)
}
