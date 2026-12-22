//! IndexTTS Conformer encoders for `[1, T, 1024]` speech features.

use candle_core::{Result, Tensor};
use candle_nn::{
    Conv1d, Conv1dConfig, Conv2d, Conv2dConfig, LayerNorm, Linear, Module, VarBuilder,
};

const INPUT_WIDTH: usize = 1024;
const WIDTH: usize = 512;
const POSITION_COUNT: usize = 5000;
const CONV_KERNEL: usize = 15;

/// Encodes `[B, T, 1024]` speech features into `[B, T/2, 512]` Conformer states.
pub(super) struct ConformerEncoder {
    subsampling: Conv2dSubsampling2,
    layers: Vec<ConformerLayer>,
    final_norm: LayerNorm,
}

impl ConformerEncoder {
    /// Loads the speaker or emotion encoder from its checkpoint prefix.
    pub(super) fn load(
        vb: VarBuilder<'_>,
        heads: usize,
        blocks: usize,
        linear_units: usize,
    ) -> Result<Self> {
        if heads == 0 || !WIDTH.is_multiple_of(heads) {
            candle_core::bail!(
                "IndexTTS Conformer width {WIDTH} is not divisible by {heads} heads"
            );
        }
        let mut layers = Vec::with_capacity(blocks);
        for index in 0..blocks {
            layers.push(ConformerLayer::load(
                vb.pp("encoders").pp(index.to_string()),
                heads,
                linear_units,
            )?);
        }
        Ok(Self {
            subsampling: Conv2dSubsampling2::load(vb.pp("embed"))?,
            layers,
            final_norm: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("after_norm"))?,
        })
    }

    /// Applies conv2d2 and Conformer blocks, returning `[B, T/2, 512]` states.
    pub(super) fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let (batch, frames, features) = input.dims3()?;
        if features != INPUT_WIDTH {
            candle_core::bail!(
                "IndexTTS Conformer expected [B,T,{INPUT_WIDTH}], got [B,{frames},{features}]"
            );
        }
        if batch == 0 {
            candle_core::bail!("IndexTTS Conformer cannot encode an empty batch");
        }
        // infer_v2 passes the channel count (1024) as each condition length. The reference clips
        // have fewer than 1024 frames, so the official masks contain only valid positions.
        let (mut hidden, position) = self.subsampling.forward(input)?;
        for layer in &self.layers {
            hidden = layer.forward(&hidden, &position)?;
        }
        self.final_norm.forward(&hidden)
    }
}

struct Conv2dSubsampling2 {
    convolution: Conv2d,
    projection: Linear,
    position: Tensor,
}

impl Conv2dSubsampling2 {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        let frequency = (INPUT_WIDTH - 1) / 2;
        Ok(Self {
            convolution: candle_nn::conv2d(
                1,
                WIDTH,
                3,
                Conv2dConfig {
                    stride: 2,
                    ..Default::default()
                },
                vb.pp("conv.0"),
            )?,
            projection: candle_nn::linear(WIDTH * frequency, WIDTH, vb.pp("out.0"))?,
            position: vb.pp("pos_enc").get((1, POSITION_COUNT, WIDTH), "pe")?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<(Tensor, Tensor)> {
        let hidden = self.convolution.forward(&input.unsqueeze(1)?)?.relu()?;
        let (batch, channels, frames, frequency) = hidden.dims4()?;
        if channels != WIDTH || frequency != (INPUT_WIDTH - 1) / 2 {
            candle_core::bail!(
                "IndexTTS conv2d2 returned incompatible channels/frequency {channels}/{frequency}"
            );
        }
        let hidden =
            hidden
                .transpose(1, 2)?
                .contiguous()?
                .reshape((batch, frames, channels * frequency))?;
        let hidden = self
            .projection
            .forward(&hidden)?
            .affine((WIDTH as f64).sqrt(), 0.0)?;
        let position = self.position.narrow(1, 0, frames)?;
        Ok((hidden, position))
    }
}

struct ConformerLayer {
    attention: RelativeAttention,
    feed_forward: PositionwiseFeedForward,
    convolution: ConvolutionModule,
    norm_attention: LayerNorm,
    norm_feed_forward: LayerNorm,
    norm_convolution: LayerNorm,
    norm_final: LayerNorm,
}

impl ConformerLayer {
    fn load(vb: VarBuilder<'_>, heads: usize, linear_units: usize) -> Result<Self> {
        Ok(Self {
            attention: RelativeAttention::load(vb.pp("self_attn"), heads)?,
            feed_forward: PositionwiseFeedForward::load(vb.pp("feed_forward"), linear_units)?,
            convolution: ConvolutionModule::load(vb.pp("conv_module"))?,
            norm_attention: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("norm_mha"))?,
            norm_feed_forward: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("norm_ff"))?,
            norm_convolution: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("norm_conv"))?,
            norm_final: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("norm_final"))?,
        })
    }

    fn forward(&self, input: &Tensor, position: &Tensor) -> Result<Tensor> {
        let attention = self
            .attention
            .forward(&self.norm_attention.forward(input)?, position)?;
        let hidden = input.broadcast_add(&attention)?;
        let convolution = self
            .convolution
            .forward(&self.norm_convolution.forward(&hidden)?)?;
        let hidden = hidden.broadcast_add(&convolution)?;
        let feed_forward = self
            .feed_forward
            .forward(&self.norm_feed_forward.forward(&hidden)?)?;
        self.norm_final
            .forward(&hidden.broadcast_add(&feed_forward)?)
    }
}

struct RelativeAttention {
    query: Linear,
    key: Linear,
    value: Linear,
    position: Linear,
    output: Linear,
    bias_u: Tensor,
    bias_v: Tensor,
    heads: usize,
    head_width: usize,
}

impl RelativeAttention {
    fn load(vb: VarBuilder<'_>, heads: usize) -> Result<Self> {
        let head_width = WIDTH / heads;
        Ok(Self {
            query: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_q"))?,
            key: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_k"))?,
            value: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_v"))?,
            position: candle_nn::linear_no_bias(WIDTH, WIDTH, vb.pp("linear_pos"))?,
            output: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_out"))?,
            bias_u: vb.get((heads, head_width), "pos_bias_u")?,
            bias_v: vb.get((heads, head_width), "pos_bias_v")?,
            heads,
            head_width,
        })
    }

    fn forward(&self, input: &Tensor, position: &Tensor) -> Result<Tensor> {
        let (batch, frames, _) = input.dims3()?;
        let shape = (batch, frames, self.heads, self.head_width);
        let query = self
            .query
            .forward(input)?
            .reshape(shape)?
            .transpose(1, 2)?
            .contiguous()?;
        let key = self
            .key
            .forward(input)?
            .reshape(shape)?
            .transpose(1, 2)?
            .contiguous()?;
        let value = self
            .value
            .forward(input)?
            .reshape(shape)?
            .transpose(1, 2)?
            .contiguous()?;
        let position = self
            .position
            .forward(position)?
            .reshape((1, frames, self.heads, self.head_width))?
            .transpose(1, 2)?
            .contiguous()?;
        let bias_shape = (1, self.heads, 1, self.head_width);
        let query_u = query.broadcast_add(&self.bias_u.reshape(bias_shape)?)?;
        let query_v = query.broadcast_add(&self.bias_v.reshape(bias_shape)?)?;
        let key_transposed = key.transpose(2, 3)?.contiguous()?;
        let position_transposed = position.transpose(2, 3)?.contiguous()?;
        let content_scores = query_u.matmul(&key_transposed)?;
        let position_scores = query_v.matmul(&position_transposed)?;
        let scores = content_scores
            .broadcast_add(&position_scores)?
            .affine(1.0 / (self.head_width as f64).sqrt(), 0.0)?;
        let weights = candle_nn::ops::softmax(&scores, 3)?;
        let context = weights
            .matmul(&value)?
            .transpose(1, 2)?
            .contiguous()?
            .reshape((batch, frames, WIDTH))?;
        self.output.forward(&context)
    }
}

struct PositionwiseFeedForward {
    input: Linear,
    output: Linear,
}

impl PositionwiseFeedForward {
    fn load(vb: VarBuilder<'_>, hidden: usize) -> Result<Self> {
        Ok(Self {
            input: candle_nn::linear(WIDTH, hidden, vb.pp("w_1"))?,
            output: candle_nn::linear(hidden, WIDTH, vb.pp("w_2"))?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        self.output.forward(&self.input.forward(input)?.silu()?)
    }
}

struct ConvolutionModule {
    pointwise_in: Conv1d,
    depthwise: Conv1d,
    normalization: LayerNorm,
    pointwise_out: Conv1d,
}

impl ConvolutionModule {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            pointwise_in: candle_nn::conv1d(
                WIDTH,
                WIDTH * 2,
                1,
                Conv1dConfig::default(),
                vb.pp("pointwise_conv1"),
            )?,
            depthwise: candle_nn::conv1d(
                WIDTH,
                WIDTH,
                CONV_KERNEL,
                Conv1dConfig {
                    padding: (CONV_KERNEL - 1) / 2,
                    groups: WIDTH,
                    ..Default::default()
                },
                vb.pp("depthwise_conv"),
            )?,
            normalization: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("norm"))?,
            pointwise_out: candle_nn::conv1d(
                WIDTH,
                WIDTH,
                1,
                Conv1dConfig::default(),
                vb.pp("pointwise_conv2"),
            )?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let channels_first = input.transpose(1, 2)?.contiguous()?;
        let gates = self.pointwise_in.forward(&channels_first)?;
        let content = gates.narrow(1, 0, WIDTH)?;
        let gate = gates.narrow(1, WIDTH, WIDTH)?;
        let hidden = content.broadcast_mul(&candle_nn::ops::sigmoid(&gate)?)?;
        let hidden = self
            .depthwise
            .forward(&hidden)?
            .transpose(1, 2)?
            .contiguous()?;
        let hidden = self
            .normalization
            .forward(&hidden)?
            .silu()?
            .transpose(1, 2)?;
        self.pointwise_out.forward(&hidden)?.transpose(1, 2)
    }
}
