//! RMS-normalized transformer blocks with rotary self-attention and U-ViT skips.

use candle_core::{Device, Result, Tensor};
use candle_nn::{Linear, Module, VarBuilder};

const MODEL_WIDTH: usize = 512;
const ATTENTION_HEADS: usize = 8;
const ATTENTION_HEAD_WIDTH: usize = MODEL_WIDTH / ATTENTION_HEADS;
const FEED_FORWARD_WIDTH: usize = 1536;
const RMS_EPSILON: f64 = 1e-5;

/// The 13-layer, 512-wide DiT transformer for hidden rows `[B,T,512]`.
pub(super) struct Transformer {
    layers: Vec<TransformerBlock>,
    norm: AdaptiveRmsNorm,
}

struct TransformerBlock {
    attention_norm: AdaptiveRmsNorm,
    attention: Attention,
    ffn_norm: AdaptiveRmsNorm,
    feed_forward: FeedForward,
    skip_in_linear: Linear,
}

struct AdaptiveRmsNorm {
    norm_weight: Tensor,
    project_layer: Linear,
    width: usize,
    eps: f64,
}

struct Attention {
    qkv: Linear,
    output: Linear,
    heads: usize,
    head_width: usize,
    width: usize,
}

struct FeedForward {
    input_gate: Linear,
    input_value: Linear,
    output: Linear,
}

/// Rotary cosine and sine values for position rows `[T, head_width/2]`.
pub(super) struct RotaryTable {
    cosine: Tensor,
    sine: Tensor,
    sequence_length: usize,
    head_width: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SkipAction {
    Emit,
    None,
    Receive,
}

impl Transformer {
    /// Loads 13 transformer layers with hidden states `[B,T,512]` and time condition `[B,1,512]`.
    pub(super) fn load(vb: VarBuilder<'_>) -> Result<Self> {
        let mut layers = Vec::with_capacity(13);
        for index in 0..13 {
            layers.push(TransformerBlock::load(vb.pp(format!("layers.{index}")))?);
        }
        Ok(Self {
            layers,
            norm: AdaptiveRmsNorm::load(vb.pp("norm"), MODEL_WIDTH)?,
        })
    }

    /// Runs rotary self-attention and U-ViT skips on `[B,T,512]` hidden rows.
    pub(super) fn forward(
        &self,
        input: &Tensor,
        time_condition: &Tensor,
        valid_lengths: &[usize],
    ) -> Result<Tensor> {
        let (batch, sequence_length, width) = input.dims3()?;
        if width != MODEL_WIDTH {
            candle_core::bail!("DiT transformer expects width {MODEL_WIDTH}, got {width}");
        }
        let mask = attention_mask(batch, sequence_length, valid_lengths, input.device())?;
        let rotary = RotaryTable::new(
            sequence_length,
            ATTENTION_HEAD_WIDTH,
            10_000.0,
            input.device(),
        )?;
        let mut hidden = input.clone();
        let mut skips = Vec::with_capacity(self.layers.len() / 2);
        for (index, layer) in self.layers.iter().enumerate() {
            match uvit_skip_action(index, self.layers.len()) {
                SkipAction::Emit => {
                    hidden = layer.forward(&hidden, time_condition, None, &rotary, &mask)?;
                    skips.push(hidden.clone());
                }
                SkipAction::None => {
                    hidden = layer.forward(&hidden, time_condition, None, &rotary, &mask)?;
                }
                SkipAction::Receive => {
                    let Some(skip) = skips.pop() else {
                        candle_core::bail!("DiT U-ViT skip stack underflow at layer {index}");
                    };
                    hidden = layer.forward(&hidden, time_condition, Some(&skip), &rotary, &mask)?;
                }
            }
        }
        if !skips.is_empty() {
            candle_core::bail!("DiT U-ViT skip stack was not fully consumed");
        }
        self.norm.forward(&hidden, time_condition)
    }
}

impl TransformerBlock {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            attention_norm: AdaptiveRmsNorm::load(vb.pp("attention_norm"), MODEL_WIDTH)?,
            attention: Attention::load(vb.pp("attention"))?,
            ffn_norm: AdaptiveRmsNorm::load(vb.pp("ffn_norm"), MODEL_WIDTH)?,
            feed_forward: FeedForward::load(vb.pp("feed_forward"))?,
            skip_in_linear: candle_nn::linear(
                MODEL_WIDTH * 2,
                MODEL_WIDTH,
                vb.pp("skip_in_linear"),
            )?,
        })
    }

    fn forward(
        &self,
        input: &Tensor,
        time_condition: &Tensor,
        skip: Option<&Tensor>,
        rotary: &RotaryTable,
        attention_mask: &Tensor,
    ) -> Result<Tensor> {
        let input = if let Some(skip) = skip {
            let joined = Tensor::cat(&[input, skip], 2)?.contiguous()?;
            self.skip_in_linear.forward(&joined)?
        } else {
            input.clone()
        };
        let normalized = self.attention_norm.forward(&input, time_condition)?;
        let attended = self
            .attention
            .forward(&normalized, rotary, attention_mask)?;
        let hidden = input.broadcast_add(&attended)?;
        let normalized = self.ffn_norm.forward(&hidden, time_condition)?;
        hidden.broadcast_add(&self.feed_forward.forward(&normalized)?)
    }
}

impl AdaptiveRmsNorm {
    fn load(vb: VarBuilder<'_>, width: usize) -> Result<Self> {
        Ok(Self {
            norm_weight: vb.pp("norm").get(width, "weight")?,
            project_layer: candle_nn::linear(width, width * 2, vb.pp("project_layer"))?,
            width,
            eps: RMS_EPSILON,
        })
    }

    fn forward(&self, input: &Tensor, condition: &Tensor) -> Result<Tensor> {
        let (_, _, width) = input.dims3()?;
        if width != self.width {
            candle_core::bail!("adaptive RMSNorm expects width {}, got {width}", self.width);
        }
        let modulation = self.project_layer.forward(condition)?;
        let scale = modulation.narrow(2, 0, self.width)?;
        let bias = modulation.narrow(2, self.width, self.width)?;
        let mean_square = input.sqr()?.mean_keepdim(2)?;
        let inverse_rms = mean_square.affine(1.0, self.eps)?.sqrt()?.recip()?;
        let normalized = input
            .broadcast_mul(&inverse_rms)?
            .broadcast_mul(&self.norm_weight.reshape((1, 1, self.width))?)?;
        normalized.broadcast_mul(&scale)?.broadcast_add(&bias)
    }
}

impl Attention {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            qkv: linear_no_bias(MODEL_WIDTH, MODEL_WIDTH * 3, vb.pp("wqkv"))?,
            output: linear_no_bias(MODEL_WIDTH, MODEL_WIDTH, vb.pp("wo"))?,
            heads: ATTENTION_HEADS,
            head_width: ATTENTION_HEAD_WIDTH,
            width: MODEL_WIDTH,
        })
    }

    fn forward(
        &self,
        input: &Tensor,
        rotary: &RotaryTable,
        attention_mask: &Tensor,
    ) -> Result<Tensor> {
        let (batch, sequence_length, _) = input.dims3()?;
        let projected = self.qkv.forward(input)?;
        let query = projected.narrow(2, 0, self.width)?.reshape((
            batch,
            sequence_length,
            self.heads,
            self.head_width,
        ))?;
        let key = projected.narrow(2, self.width, self.width)?.reshape((
            batch,
            sequence_length,
            self.heads,
            self.head_width,
        ))?;
        let value = projected.narrow(2, self.width * 2, self.width)?.reshape((
            batch,
            sequence_length,
            self.heads,
            self.head_width,
        ))?;
        let query = apply_rotary(&query, rotary)?
            .transpose(1, 2)?
            .contiguous()?;
        let key = apply_rotary(&key, rotary)?.transpose(1, 2)?.contiguous()?;
        let value = value.transpose(1, 2)?.contiguous()?;
        let scaling = (1.0 / (self.head_width as f64).sqrt()).sqrt();
        let query = query.affine(scaling, 0.0)?;
        let key = key.affine(scaling, 0.0)?;
        let scores = query
            .matmul(&key.transpose(2, 3)?.contiguous()?)?
            .broadcast_add(attention_mask)?;
        let probabilities = candle_nn::ops::softmax(&scores, 3)?;
        let attended = probabilities
            .matmul(&value)?
            .transpose(1, 2)?
            .contiguous()?
            .reshape((batch, sequence_length, self.width))?;
        self.output.forward(&attended)
    }
}

impl FeedForward {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            input_gate: linear_no_bias(MODEL_WIDTH, FEED_FORWARD_WIDTH, vb.pp("w1"))?,
            input_value: linear_no_bias(MODEL_WIDTH, FEED_FORWARD_WIDTH, vb.pp("w3"))?,
            output: linear_no_bias(FEED_FORWARD_WIDTH, MODEL_WIDTH, vb.pp("w2"))?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let gate = candle_nn::ops::silu(&self.input_gate.forward(input)?)?;
        let value = self.input_value.forward(input)?;
        self.output.forward(&gate.broadcast_mul(&value)?)
    }
}

impl RotaryTable {
    /// Builds base-10000 rotary positions for cosine and sine rows `[T, head_width/2]`.
    pub(super) fn new(
        sequence_length: usize,
        head_width: usize,
        base: f64,
        device: &Device,
    ) -> Result<Self> {
        if head_width == 0 || !head_width.is_multiple_of(2) || sequence_length == 0 {
            candle_core::bail!("rotary positions need positive sequence and even head widths");
        }
        let half_width = head_width / 2;
        let mut angles = Vec::with_capacity(sequence_length * half_width);
        for position in 0..sequence_length {
            for pair in 0..half_width {
                let exponent = (2 * pair) as f32 / head_width as f32;
                let frequency = 1.0_f32 / (base as f32).powf(exponent);
                angles.push(position as f32 * frequency);
            }
        }
        let angles = Tensor::from_vec(angles, (sequence_length, half_width), &Device::Cpu)?;
        Ok(Self {
            cosine: angles.cos()?.to_device(device)?,
            sine: angles.sin()?.to_device(device)?,
            sequence_length,
            head_width,
        })
    }
}

fn apply_rotary(input: &Tensor, rotary: &RotaryTable) -> Result<Tensor> {
    let (batch, sequence_length, heads, head_width) = input.dims4()?;
    if sequence_length != rotary.sequence_length || head_width != rotary.head_width {
        candle_core::bail!("rotary table shape does not match attention input");
    }
    let half_width = head_width / 2;
    let pairs = input.reshape((batch, sequence_length, heads, half_width, 2))?;
    let even = pairs.narrow(4, 0, 1)?.squeeze(4)?;
    let odd = pairs.narrow(4, 1, 1)?.squeeze(4)?;
    let cosine = rotary.cosine.reshape((1, sequence_length, 1, half_width))?;
    let sine = rotary.sine.reshape((1, sequence_length, 1, half_width))?;
    let rotated_even = even
        .broadcast_mul(&cosine)?
        .broadcast_sub(&odd.broadcast_mul(&sine)?)?;
    let rotated_odd = odd
        .broadcast_mul(&cosine)?
        .broadcast_add(&even.broadcast_mul(&sine)?)?;
    Tensor::stack(&[&rotated_even, &rotated_odd], 4)?.reshape((
        batch,
        sequence_length,
        heads,
        head_width,
    ))
}

fn attention_mask(
    batch: usize,
    sequence_length: usize,
    valid_lengths: &[usize],
    device: &Device,
) -> Result<Tensor> {
    if valid_lengths.is_empty() || (valid_lengths.len() != 1 && valid_lengths.len() != batch) {
        candle_core::bail!(
            "DiT expected one or {batch} valid lengths, got {}",
            valid_lengths.len()
        );
    }
    let mut values = Vec::with_capacity(batch * sequence_length);
    for batch_index in 0..batch {
        let valid = if valid_lengths.len() == 1 {
            valid_lengths[0]
        } else {
            valid_lengths[batch_index]
        }
        .min(sequence_length);
        if valid == 0 {
            candle_core::bail!("DiT attention requires at least one valid key");
        }
        values.extend((0..sequence_length).map(|position| {
            if position < valid {
                0.0_f32
            } else {
                f32::NEG_INFINITY
            }
        }));
    }
    Tensor::from_vec(values, (batch, 1, 1, sequence_length), device)
}

fn uvit_skip_action(layer: usize, layer_count: usize) -> SkipAction {
    let center = layer_count / 2;
    if layer < center {
        SkipAction::Emit
    } else if layer > center {
        SkipAction::Receive
    } else {
        SkipAction::None
    }
}

fn linear_no_bias(input: usize, output: usize, vb: VarBuilder<'_>) -> Result<Linear> {
    let weight = vb.get((output, input), "weight")?;
    Ok(Linear::new(weight, None))
}

#[cfg(test)]
#[path = "dit_block_tests.rs"]
mod tests;
