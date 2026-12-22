//! Wav2Vec2-BERT conformer layers operating on `[batch, frames, 1024]` features.

use candle_core::{DType, Device, Result, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, Embedding, LayerNorm, Linear, Module, VarBuilder};

const WIDTH: usize = 1024;
const HEADS: usize = 16;
const HEAD_WIDTH: usize = WIDTH / HEADS;
const FEED_FORWARD: usize = 4096;
const LEFT_CONTEXT: usize = 64;
const RIGHT_CONTEXT: usize = 8;
const CONV_KERNEL: usize = 31;
const LAYER_NORM_EPS: f64 = 1e-5;

/// One Wav2Vec2-BERT conformer block mapping `[batch, frames, 1024]` to the same shape.
pub(crate) struct BertLayer {
    ffn1: FeedForward,
    attention: RelativeSelfAttention,
    conv: ConvolutionModule,
    ffn2: FeedForward,
    final_norm: LayerNorm,
}

impl BertLayer {
    /// Loads one checkpoint layer from `encoder.layers.{index}`.
    pub(crate) fn load(index: usize, vb: VarBuilder<'_>) -> Result<Self> {
        let layer = vb.pp("encoder.layers").pp(index.to_string());
        Ok(Self {
            ffn1: FeedForward::load(layer.pp("ffn1"), layer.pp("ffn1_layer_norm"))?,
            attention: RelativeSelfAttention::load(
                layer.pp("self_attn"),
                layer.pp("self_attn_layer_norm"),
            )?,
            conv: ConvolutionModule::load(layer.pp("conv_module"))?,
            ffn2: FeedForward::load(layer.pp("ffn2"), layer.pp("ffn2_layer_norm"))?,
            final_norm: candle_nn::layer_norm(WIDTH, LAYER_NORM_EPS, layer.pp("final_layer_norm"))?,
        })
    }

    /// Runs the conformer block using relative buckets `[frames, frames]` and features `[B,T,1024]`.
    pub(crate) fn forward(&self, input: &Tensor, relative_buckets: &Tensor) -> Result<Tensor> {
        let hidden = add_scaled(&self.ffn1.forward(input)?, input, 0.5)?;
        let hidden = add_residual(
            &self
                .attention
                .forward(&self.attention.norm.forward(&hidden)?, relative_buckets)?,
            &hidden,
        )?;
        let hidden = add_residual(&self.conv.forward(&hidden)?, &hidden)?;
        let hidden = add_scaled(&self.ffn2.forward(&hidden)?, &hidden, 0.5)?;
        self.final_norm.forward(&hidden)
    }
}

struct FeedForward {
    norm: LayerNorm,
    intermediate: Linear,
    output: Linear,
}

impl FeedForward {
    fn load(vb: VarBuilder<'_>, norm_vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            norm: candle_nn::layer_norm(WIDTH, LAYER_NORM_EPS, norm_vb)?,
            intermediate: candle_nn::linear(WIDTH, FEED_FORWARD, vb.pp("intermediate_dense"))?,
            output: candle_nn::linear(FEED_FORWARD, WIDTH, vb.pp("output_dense"))?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let hidden = swish(&self.intermediate.forward(&self.norm.forward(input)?)?)?;
        self.output.forward(&hidden)
    }
}

struct RelativeSelfAttention {
    norm: LayerNorm,
    query: Linear,
    key: Linear,
    value: Linear,
    output: Linear,
    distance_embedding: Embedding,
}

impl RelativeSelfAttention {
    fn load(vb: VarBuilder<'_>, norm_vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            norm: candle_nn::layer_norm(WIDTH, LAYER_NORM_EPS, norm_vb)?,
            query: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_q"))?,
            key: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_k"))?,
            value: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_v"))?,
            output: candle_nn::linear(WIDTH, WIDTH, vb.pp("linear_out"))?,
            distance_embedding: candle_nn::embedding(
                LEFT_CONTEXT + RIGHT_CONTEXT + 1,
                HEAD_WIDTH,
                vb.pp("distance_embedding"),
            )?,
        })
    }

    fn forward(&self, input: &Tensor, relative_buckets: &Tensor) -> Result<Tensor> {
        let (batch, frames, _) = input.dims3()?;
        let shape = (batch, frames, HEADS, HEAD_WIDTH);
        let query = self.query.forward(input)?.reshape(shape)?.transpose(1, 2)?;
        let key = self.key.forward(input)?.reshape(shape)?.transpose(1, 2)?;
        let value = self.value.forward(input)?.reshape(shape)?.transpose(1, 2)?;
        let query = query.contiguous()?;
        let mut scores = query
            .matmul(&key.transpose(2, 3)?.contiguous()?)?
            .affine(1.0 / (HEAD_WIDTH as f64).sqrt(), 0.0)?;
        let position_table = self
            .distance_embedding
            .embeddings()
            .transpose(0, 1)?
            .contiguous()?;
        let relative_query_scores = query
            .reshape((batch * HEADS * frames, HEAD_WIDTH))?
            .matmul(&position_table)?
            .reshape((batch, HEADS, frames, LEFT_CONTEXT + RIGHT_CONTEXT + 1))?;
        let relative_scores = relative_query_scores
            .gather(
                &relative_buckets
                    .unsqueeze(0)?
                    .unsqueeze(0)?
                    .broadcast_as((batch, HEADS, frames, frames))?
                    .contiguous()?,
                3,
            )?
            .affine(1.0 / (HEAD_WIDTH as f64).sqrt(), 0.0)?;
        scores = scores.broadcast_add(&relative_scores)?;
        let context = candle_nn::ops::softmax(&scores, 3)?.matmul(&value.contiguous()?)?;
        let context = context.transpose(1, 2)?.reshape((batch, frames, WIDTH))?;
        self.output.forward(&context)
    }
}

struct ConvolutionModule {
    norm: LayerNorm,
    pointwise_in: Conv1d,
    depthwise: Conv1d,
    depthwise_norm: LayerNorm,
    pointwise_out: Conv1d,
}

impl ConvolutionModule {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        let pointwise = Conv1dConfig::default();
        let depthwise = Conv1dConfig {
            groups: WIDTH,
            ..Default::default()
        };
        Ok(Self {
            norm: candle_nn::layer_norm(WIDTH, LAYER_NORM_EPS, vb.pp("layer_norm"))?,
            pointwise_in: candle_nn::conv1d_no_bias(
                WIDTH,
                WIDTH * 2,
                1,
                pointwise,
                vb.pp("pointwise_conv1"),
            )?,
            depthwise: candle_nn::conv1d_no_bias(
                WIDTH,
                WIDTH,
                CONV_KERNEL,
                depthwise,
                vb.pp("depthwise_conv"),
            )?,
            depthwise_norm: candle_nn::layer_norm(
                WIDTH,
                LAYER_NORM_EPS,
                vb.pp("depthwise_layer_norm"),
            )?,
            pointwise_out: candle_nn::conv1d_no_bias(
                WIDTH,
                WIDTH,
                1,
                pointwise,
                vb.pp("pointwise_conv2"),
            )?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let (batch, _frames, _) = input.dims3()?;
        let hidden = self.norm.forward(input)?.transpose(1, 2)?;
        let parts = self.pointwise_in.forward(&hidden)?.chunk(2, 1)?;
        let hidden = parts[0].broadcast_mul(&candle_nn::ops::sigmoid(&parts[1])?)?;
        let zeros = Tensor::zeros((batch, WIDTH, CONV_KERNEL - 1), DType::F32, input.device())?;
        let hidden = Tensor::cat(&[&zeros, &hidden], 2)?;
        let hidden = self.depthwise.forward(&hidden)?;
        let hidden = self
            .depthwise_norm
            .forward(&hidden.transpose(1, 2)?.contiguous()?)?
            .transpose(1, 2)?;
        let hidden = swish(&hidden)?;
        self.pointwise_out.forward(&hidden)?.transpose(1, 2)
    }
}

/// Maps a query/key frame pair into the 73-entry relative-position table.
pub(crate) fn relative_position_bucket(
    query: i32,
    key: i32,
    left_context: usize,
    right_context: usize,
) -> usize {
    let distance = (key - query).clamp(-(left_context as i32), right_context as i32);
    (distance + left_context as i32) as usize
}

/// Builds `[query_frames, key_frames]` relative-position IDs for Wav2Vec2-BERT attention.
pub(crate) fn relative_position_buckets(
    query_frames: usize,
    key_frames: usize,
    device: &Device,
) -> Result<Tensor> {
    let mut buckets = Vec::with_capacity(query_frames * key_frames);
    for query in 0..query_frames {
        for key in 0..key_frames {
            buckets.push(relative_position_bucket(
                query as i32,
                key as i32,
                LEFT_CONTEXT,
                RIGHT_CONTEXT,
            ) as u32);
        }
    }
    Tensor::from_vec(buckets, (query_frames, key_frames), device)
}

fn swish(input: &Tensor) -> Result<Tensor> {
    input.silu()
}

fn add_residual(update: &Tensor, residual: &Tensor) -> Result<Tensor> {
    update + residual
}

fn add_scaled(update: &Tensor, residual: &Tensor, scale: f64) -> Result<Tensor> {
    &update.affine(scale, 0.0)? + residual
}

#[cfg(test)]
mod tests {
    use super::relative_position_bucket;

    #[test]
    fn relative_key_distance_clamps_asymmetric_context() {
        assert_eq!(relative_position_bucket(0, 0, 64, 8), 64);
        assert_eq!(relative_position_bucket(0, 8, 64, 8), 72);
        assert_eq!(relative_position_bucket(0, 80, 64, 8), 72);
        assert_eq!(relative_position_bucket(80, 0, 64, 8), 0);
        assert_eq!(relative_position_bucket(4, 0, 64, 8), 60);
    }
}
