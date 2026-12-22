//! Weight-normalized 8-layer WaveNet head for DiT activations `[B,512,T]`.

use candle_core::{Result, Tensor};
use candle_nn::VarBuilder;

use super::super::weights::fold_weight_norm;

const HIDDEN_CHANNELS: usize = 512;
const GATE_CHANNELS: usize = HIDDEN_CHANNELS * 2;
const LAYER_COUNT: usize = 8;
const KERNEL_SIZE: usize = 5;

/// Time-conditioned WaveNet mapping `[B,512,T]` and `[B,512,1]` to `[B,512,T]`.
pub(super) struct WaveNet {
    condition: WeightNormConv1d,
    input_layers: Vec<WeightNormConv1d>,
    residual_skip_layers: Vec<WeightNormConv1d>,
}

struct WeightNormConv1d {
    weight: Tensor,
    bias: Tensor,
    output_channels: usize,
    padding: usize,
    dilation: usize,
}

impl WaveNet {
    /// Loads F32 filters from `net.cfm.estimator.wavenet` for activations `[B,512,T]`.
    pub(super) fn load(vb: VarBuilder<'_>) -> Result<Self> {
        let condition = WeightNormConv1d::load(
            vb.pp("cond_layer.conv.conv"),
            HIDDEN_CHANNELS,
            GATE_CHANNELS * LAYER_COUNT,
            1,
            0,
            1,
        )?;
        let mut input_layers = Vec::with_capacity(LAYER_COUNT);
        let mut residual_skip_layers = Vec::with_capacity(LAYER_COUNT);
        for index in 0..LAYER_COUNT {
            input_layers.push(WeightNormConv1d::load(
                vb.pp(format!("in_layers.{index}.conv.conv")),
                HIDDEN_CHANNELS,
                GATE_CHANNELS,
                KERNEL_SIZE,
                (KERNEL_SIZE - 1) / 2,
                1,
            )?);
            let output_channels = if index + 1 == LAYER_COUNT {
                HIDDEN_CHANNELS
            } else {
                GATE_CHANNELS
            };
            residual_skip_layers.push(WeightNormConv1d::load(
                vb.pp(format!("res_skip_layers.{index}.conv.conv")),
                HIDDEN_CHANNELS,
                output_channels,
                1,
                0,
                1,
            )?);
        }
        Ok(Self {
            condition,
            input_layers,
            residual_skip_layers,
        })
    }

    /// Applies gated residual skips to `[B,512,T]`, time `[B,512,1]`, and mask `[B,1,T]`.
    pub(super) fn forward(
        &self,
        input: &Tensor,
        time_condition: &Tensor,
        mask: &Tensor,
    ) -> Result<Tensor> {
        let (batch, channels, frames) = input.dims3()?;
        if channels != HIDDEN_CHANNELS {
            candle_core::bail!("WaveNet expects {HIDDEN_CHANNELS} input channels, got {channels}");
        }
        if mask.dims() != [batch, 1, frames] {
            candle_core::bail!("WaveNet expects mask `[B,1,T]`, got {:?}", mask.dims());
        }
        let condition = self.condition.forward(time_condition)?;
        let mut hidden = input.clone();
        let mut output = Tensor::zeros_like(input)?;
        for (index, (input_layer, residual_skip)) in self
            .input_layers
            .iter()
            .zip(&self.residual_skip_layers)
            .enumerate()
        {
            let projected = input_layer.forward(&hidden)?;
            let condition_offset = index * GATE_CHANNELS;
            let condition_layer = condition
                .narrow(1, condition_offset, GATE_CHANNELS)?
                .broadcast_as((batch, GATE_CHANNELS, frames))?;
            let tanh_gate = projected
                .narrow(1, 0, HIDDEN_CHANNELS)?
                .broadcast_add(&condition_layer.narrow(1, 0, HIDDEN_CHANNELS)?)?
                .tanh()?;
            let sigmoid_input = projected
                .narrow(1, HIDDEN_CHANNELS, HIDDEN_CHANNELS)?
                .broadcast_add(&condition_layer.narrow(1, HIDDEN_CHANNELS, HIDDEN_CHANNELS)?)?;
            let sigmoid_gate = candle_nn::ops::sigmoid(&sigmoid_input)?;
            let activated = tanh_gate.broadcast_mul(&sigmoid_gate)?;
            let residual_skip = residual_skip.forward(&activated)?;
            if index + 1 < LAYER_COUNT {
                let residual = residual_skip.narrow(1, 0, HIDDEN_CHANNELS)?;
                let skip = residual_skip.narrow(1, HIDDEN_CHANNELS, HIDDEN_CHANNELS)?;
                hidden = hidden.broadcast_add(&residual)?.broadcast_mul(mask)?;
                output = output.broadcast_add(&skip)?;
            } else {
                output = output.broadcast_add(&residual_skip)?;
            }
        }
        output.broadcast_mul(mask)
    }
}

impl WeightNormConv1d {
    fn load(
        vb: VarBuilder<'_>,
        input_channels: usize,
        output_channels: usize,
        kernel_size: usize,
        padding: usize,
        dilation: usize,
    ) -> Result<Self> {
        let weight_v = vb.get((output_channels, input_channels, kernel_size), "weight_v")?;
        let weight_g = vb.get((output_channels, 1, 1), "weight_g")?;
        let weight = fold_weight_norm(&weight_v, &weight_g, 0)?;
        let bias = vb.get(output_channels, "bias")?;
        Ok(Self {
            weight,
            bias,
            output_channels,
            padding,
            dilation,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        reflect_pad_time(input, self.padding)?
            .conv1d(&self.weight, 0, 1, self.dilation, 1)?
            .broadcast_add(&self.bias.reshape((1, self.output_channels, 1))?)
    }
}

fn reflect_pad_time(input: &Tensor, padding: usize) -> Result<Tensor> {
    let (_, _, frames) = input.dims3()?;
    if padding == 0 {
        return Ok(input.clone());
    }
    if frames <= padding {
        candle_core::bail!(
            "WaveNet reflection padding {padding} requires more than {padding} input frames"
        );
    }
    let indexes = (0..frames + padding * 2)
        .map(|position| {
            let source = position as isize - padding as isize;
            let reflected = if source < 0 {
                -source
            } else if source >= frames as isize {
                2 * frames as isize - 2 - source
            } else {
                source
            };
            reflected as u32
        })
        .collect::<Vec<_>>();
    let indexes = Tensor::from_vec(indexes.clone(), indexes.len(), input.device())?;
    input.contiguous()?.index_select(&indexes, 2)
}

#[cfg(test)]
mod tests {
    use candle_core::{Device, Tensor};

    use super::reflect_pad_time;

    #[test]
    fn reflect_padding_excludes_edge_frames() {
        let input = Tensor::from_vec(vec![1.0_f32, 2.0, 3.0], (1, 1, 3), &Device::Cpu).unwrap();
        let padded = reflect_pad_time(&input, 2).unwrap();
        assert_eq!(
            padded.flatten_all().unwrap().to_vec1::<f32>().unwrap(),
            [3.0, 2.0, 1.0, 2.0, 3.0, 2.0, 1.0]
        );
    }
}
