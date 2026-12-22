//! DiT estimator mapping mel state, prompt, semantic condition and style to velocity `[B,80,T]`.

use candle_core::{Result, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, Linear, Module, VarBuilder};

use super::super::weights::fold_weight_norm;
use super::dit_block::Transformer;
use super::wavenet::WaveNet;

const MEL_CHANNELS: usize = 80;
const STYLE_WIDTH: usize = 192;
const CONDITION_WIDTH: usize = 512;
const HIDDEN_WIDTH: usize = 512;
const POSITION_COUNT: usize = 16_384;
const TIME_FREQUENCIES: usize = 128;
const TIME_SCALE: f64 = 1000.0;

/// DiT estimator for state/prompt `[B,80,T]`, condition `[B,T,512]`, and velocity `[B,80,T]`.
pub(super) struct DiT {
    condition_projection: Linear,
    condition_merge: Linear,
    time_embedder: TimestepEmbedder,
    time_embedder_wavenet: TimestepEmbedder,
    transformer: Transformer,
    long_skip: Linear,
    wave_input: Linear,
    wavenet: WaveNet,
    wave_residual: Linear,
    final_layer: FinalLayer,
    output: Conv1d,
}

struct TimestepEmbedder {
    frequencies: Tensor,
    input: Linear,
    output: Linear,
}

struct FinalLayer {
    modulation: Linear,
    output: Linear,
}

impl DiT {
    /// Loads the F32 estimator from `net.cfm.estimator` for inputs `[B,80,T]` and `[B,T,512]`.
    pub(super) fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            condition_projection: candle_nn::linear(
                CONDITION_WIDTH,
                HIDDEN_WIDTH,
                vb.pp("cond_projection"),
            )?,
            condition_merge: candle_nn::linear(
                HIDDEN_WIDTH + MEL_CHANNELS * 2 + STYLE_WIDTH,
                HIDDEN_WIDTH,
                vb.pp("cond_x_merge_linear"),
            )?,
            time_embedder: TimestepEmbedder::load(vb.pp("t_embedder"))?,
            time_embedder_wavenet: TimestepEmbedder::load(vb.pp("t_embedder2"))?,
            transformer: Transformer::load(vb.pp("transformer"))?,
            long_skip: candle_nn::linear(
                HIDDEN_WIDTH + MEL_CHANNELS,
                HIDDEN_WIDTH,
                vb.pp("skip_linear"),
            )?,
            wave_input: candle_nn::linear(HIDDEN_WIDTH, HIDDEN_WIDTH, vb.pp("conv1"))?,
            wavenet: WaveNet::load(vb.pp("wavenet"))?,
            wave_residual: candle_nn::linear(HIDDEN_WIDTH, HIDDEN_WIDTH, vb.pp("res_projection"))?,
            final_layer: FinalLayer::load(vb.pp("final_layer"))?,
            output: candle_nn::conv1d(
                HIDDEN_WIDTH,
                MEL_CHANNELS,
                1,
                Conv1dConfig::default(),
                vb.pp("conv2"),
            )?,
        })
    }

    /// Predicts `[B,80,T]` from state/prompt `[B,80,T]`, time `[B]`, style `[B,192]`, and condition `[B,T,512]`.
    pub(super) fn forward(
        &self,
        x: &Tensor,
        prompt_x: &Tensor,
        valid_lengths: &[usize],
        time: &Tensor,
        style: &Tensor,
        condition: &Tensor,
    ) -> Result<Tensor> {
        let (batch, mel_channels, frames) = x.dims3()?;
        if mel_channels != MEL_CHANNELS || prompt_x.dims() != x.dims() {
            candle_core::bail!("DiT expects matching state and prompt `[B,80,T]` tensors");
        }
        if frames > POSITION_COUNT {
            candle_core::bail!("DiT position table supports at most {POSITION_COUNT} frames");
        }
        if time.dims1()? != batch {
            candle_core::bail!("DiT time input must have shape `[B]` for batch {batch}");
        }
        if style.dims() != [batch, STYLE_WIDTH] {
            candle_core::bail!("DiT style must have shape `[B,{STYLE_WIDTH}]`");
        }
        if condition.dims() != [batch, frames, CONDITION_WIDTH] {
            candle_core::bail!("DiT semantic condition must have shape `[B,T,{CONDITION_WIDTH}]`");
        }

        let time_embedding = self.time_embedder.forward(time)?;
        let wave_mask = sequence_mask(batch, frames, valid_lengths, x.device())?;
        let projected_condition = self.condition_projection.forward(condition)?;
        let x_transposed = x.transpose(1, 2)?.contiguous()?;
        let prompt_transposed = prompt_x.transpose(1, 2)?.contiguous()?;
        let repeated_style = style
            .unsqueeze(1)?
            .broadcast_as((batch, frames, STYLE_WIDTH))?;
        let merged = Tensor::cat(
            &[
                &x_transposed,
                &prompt_transposed,
                &projected_condition,
                &repeated_style,
            ],
            2,
        )?
        .contiguous()?;
        let merged = self.condition_merge.forward(&merged)?;
        let time_condition = time_embedding.unsqueeze(1)?;
        let transformed = self
            .transformer
            .forward(&merged, &time_condition, valid_lengths)?;
        let long_skip = Tensor::cat(&[&transformed, &x_transposed], 2)?.contiguous()?;
        let long_skip = self.long_skip.forward(&long_skip)?;

        let wave_input = self
            .wave_input
            .forward(&long_skip)?
            .transpose(1, 2)?
            .contiguous()?;
        let wave_time = self.time_embedder_wavenet.forward(time)?.unsqueeze(2)?;
        let wave_output = self
            .wavenet
            .forward(&wave_input, &wave_time, &wave_mask)?
            .transpose(1, 2)?
            .broadcast_add(&self.wave_residual.forward(&long_skip)?)?;
        let projected = self.final_layer.forward(&wave_output, &time_embedding)?;
        self.output
            .forward(&projected.transpose(1, 2)?.contiguous()?)
    }
}

fn sequence_mask(
    batch: usize,
    frames: usize,
    valid_lengths: &[usize],
    device: &candle_core::Device,
) -> Result<Tensor> {
    if valid_lengths.is_empty() || (valid_lengths.len() != 1 && valid_lengths.len() != batch) {
        candle_core::bail!(
            "DiT expected one or {batch} valid lengths, got {}",
            valid_lengths.len()
        );
    }
    let mut values = Vec::with_capacity(batch * frames);
    for batch_index in 0..batch {
        let valid = if valid_lengths.len() == 1 {
            valid_lengths[0]
        } else {
            valid_lengths[batch_index]
        };
        values.extend((0..frames).map(|position| if position < valid { 1.0_f32 } else { 0.0_f32 }));
    }
    Tensor::from_vec(values, (batch, 1, frames), device)
}

impl TimestepEmbedder {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            frequencies: vb.get(TIME_FREQUENCIES, "freqs")?,
            input: candle_nn::linear(TIME_FREQUENCIES * 2, HIDDEN_WIDTH, vb.pp("mlp.0"))?,
            output: candle_nn::linear(HIDDEN_WIDTH, HIDDEN_WIDTH, vb.pp("mlp.2"))?,
        })
    }

    fn forward(&self, time: &Tensor) -> Result<Tensor> {
        let batch = time.dims1()?;
        let arguments = time
            .reshape((batch, 1))?
            .affine(TIME_SCALE, 0.0)?
            .broadcast_mul(&self.frequencies.reshape((1, TIME_FREQUENCIES))?)?;
        let cosine = arguments.cos()?;
        let sine = arguments.sin()?;
        let embedding = Tensor::cat(&[&cosine, &sine], 1)?.contiguous()?;
        let hidden = candle_nn::ops::silu(&self.input.forward(&embedding)?)?;
        self.output.forward(&hidden)
    }
}

impl FinalLayer {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            modulation: candle_nn::linear(
                HIDDEN_WIDTH,
                HIDDEN_WIDTH * 2,
                vb.pp("adaLN_modulation.1"),
            )?,
            output: folded_weight_norm_linear(HIDDEN_WIDTH, HIDDEN_WIDTH, vb.pp("linear"))?,
        })
    }

    fn forward(&self, input: &Tensor, time_condition: &Tensor) -> Result<Tensor> {
        let mean = input.mean_keepdim(2)?;
        let centered = input.broadcast_sub(&mean)?;
        let variance = centered.sqr()?.mean_keepdim(2)?;
        let inverse_standard_deviation = variance.affine(1.0, 1e-6)?.sqrt()?.recip()?;
        let normalized = centered.broadcast_mul(&inverse_standard_deviation)?;
        let modulation_input = candle_nn::ops::silu(time_condition)?;
        let modulation = self.modulation.forward(&modulation_input)?;
        let shift = modulation.narrow(1, 0, HIDDEN_WIDTH)?.unsqueeze(1)?;
        let scale = modulation
            .narrow(1, HIDDEN_WIDTH, HIDDEN_WIDTH)?
            .unsqueeze(1)?
            .affine(1.0, 1.0)?;
        let modulated = normalized.broadcast_mul(&scale)?.broadcast_add(&shift)?;
        self.output.forward(&modulated)
    }
}

fn folded_weight_norm_linear(input: usize, output: usize, vb: VarBuilder<'_>) -> Result<Linear> {
    let weight_v = vb.get((output, input), "weight_v")?;
    let weight_g = vb.get((output, 1), "weight_g")?;
    let weight = fold_weight_norm(&weight_v, &weight_g, 0)?;
    let bias = vb.get(output, "bias")?;
    Ok(Linear::new(weight, Some(bias)))
}

#[cfg(test)]
mod tests {
    use candle_core::Device;

    use super::sequence_mask;

    #[test]
    fn sequence_mask_pads_each_batch_row_to_zero() {
        let mask = sequence_mask(2, 4, &[2, 4], &Device::Cpu).unwrap();
        let values = mask.flatten_all().unwrap().to_vec1::<f32>().unwrap();
        assert_eq!(values, [1.0, 1.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0]);
        assert_eq!(mask.dims(), [2, 1, 4]);
    }
}
