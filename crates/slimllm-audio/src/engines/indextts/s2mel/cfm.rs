//! Fixed 25-step Euler conditional flow matching with batched guidance.

use candle_core::{DType, Result, Tensor};
use candle_nn::VarBuilder;

use super::super::stop_if_cancelled;
use super::dit::DiT;
use crate::traits::Cancel;

const MEL_CHANNELS: usize = 80;
const STYLE_WIDTH: usize = 192;
const CONDITION_WIDTH: usize = 512;
const GUIDANCE: f64 = 0.7;
const EULER_STEPS: usize = 25;

/// Conditional flow matcher returning full `[1,80,T]` mel states from noise `[1,80,T]`.
pub(super) struct Cfm {
    estimator: DiT,
}

impl Cfm {
    /// Loads the DiT estimator for noise/prompt `[B,80,T]` and condition `[B,T,512]`.
    pub(super) fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            estimator: DiT::load(vb.pp("estimator"))?,
        })
    }

    /// Runs on state/prompt `[B,80,T]`, lengths `[N]`, time `[B]`, style `[B,192]`, and condition `[B,T,512]`.
    pub(super) fn estimate(
        &self,
        x: &Tensor,
        prompt_x: &Tensor,
        valid_lengths: &[usize],
        time: &Tensor,
        style: &Tensor,
        condition: &Tensor,
    ) -> Result<Tensor> {
        self.estimator
            .forward(x, prompt_x, valid_lengths, time, style, condition)
    }

    /// Solves 25 steps, checking `cancel` before each, from noise `[1,80,T]`, prompt `[1,80,P]`, condition `[1,T,512]`, and style `[1,192]`.
    pub(super) fn solve(
        &self,
        noise: &Tensor,
        ref_mel: &Tensor,
        condition: &Tensor,
        style: &Tensor,
        cancel: &Cancel,
    ) -> Result<Tensor> {
        let (batch, mel_channels, frames) = noise.dims3()?;
        let (prompt_batch, prompt_channels, prompt_frames) = ref_mel.dims3()?;
        if batch != 1 || prompt_batch != 1 || mel_channels != MEL_CHANNELS {
            candle_core::bail!("CFM expects noise `[1,80,T]` and reference mel `[1,80,P]`");
        }
        if prompt_channels != MEL_CHANNELS || prompt_frames == 0 || prompt_frames >= frames {
            candle_core::bail!("CFM prompt length must be positive and shorter than total length");
        }
        if condition.dims() != [1, frames, CONDITION_WIDTH] {
            candle_core::bail!("CFM condition must have shape `[1,T,{CONDITION_WIDTH}]`");
        }
        if style.dims() != [1, STYLE_WIDTH] {
            candle_core::bail!("CFM style must have shape `[1,{STYLE_WIDTH}]`");
        }

        let prompt_tail = Tensor::zeros(
            (1, MEL_CHANNELS, frames - prompt_frames),
            DType::F32,
            noise.device(),
        )?;
        let prompt_x = Tensor::cat(&[ref_mel, &prompt_tail], 2)?;
        let zero_prompt = Tensor::zeros_like(&prompt_x)?;
        let zero_style = Tensor::zeros_like(style)?;
        let zero_condition = Tensor::zeros_like(condition)?;
        let stacked_prompt = Tensor::cat(&[&prompt_x, &zero_prompt], 0)?;
        let stacked_style = Tensor::cat(&[style, &zero_style], 0)?;
        let stacked_condition = Tensor::cat(&[condition, &zero_condition], 0)?;
        let valid_lengths = [frames];
        let time_span = (0..=EULER_STEPS)
            .map(|index| index as f32 / EULER_STEPS as f32)
            .collect::<Vec<_>>();
        let mut time = time_span[0];
        let mut x = zero_prompt_region(noise, prompt_frames)?;

        for step in 1..=EULER_STEPS {
            // Steps only queue GPU work; wait for the last one so a cancel is seen in time.
            noise.device().synchronize()?;
            stop_if_cancelled(cancel)?;
            let dt = time_span[step] - time_span[step - 1];
            let stacked_x = Tensor::cat(&[&x, &x], 0)?;
            let stacked_time = Tensor::from_vec(vec![time, time], 2, noise.device())?;
            let estimated = self.estimate(
                &stacked_x,
                &stacked_prompt,
                &valid_lengths,
                &stacked_time,
                &stacked_style,
                &stacked_condition,
            )?;
            let conditional = estimated.narrow(0, 0, 1)?;
            let unconditional = estimated.narrow(0, 1, 1)?;
            let guided = conditional
                .affine(1.0 + GUIDANCE, 0.0)?
                .broadcast_add(&unconditional.affine(-GUIDANCE, 0.0)?)?;
            let next = x.broadcast_add(&guided.affine(dt as f64, 0.0)?)?;
            x = zero_prompt_region(&next, prompt_frames)?;
            time += dt;
        }
        Ok(x)
    }
}

fn zero_prompt_region(input: &Tensor, prompt_frames: usize) -> Result<Tensor> {
    let (batch, channels, frames) = input.dims3()?;
    if prompt_frames > frames {
        candle_core::bail!("CFM prompt length {prompt_frames} exceeds frame count {frames}");
    }
    let zero_prefix = Tensor::zeros((batch, channels, prompt_frames), DType::F32, input.device())?;
    let tail = input.narrow(2, prompt_frames, frames - prompt_frames)?;
    Tensor::cat(&[&zero_prefix, &tail], 2)
}

#[cfg(test)]
mod tests {
    use super::{CONDITION_WIDTH, Cfm, MEL_CHANNELS, STYLE_WIDTH};
    use crate::traits::Cancel;
    use candle_core::{DType, Device, Tensor};
    use candle_nn::VarBuilder;

    #[test]
    fn a_cancelled_solve_stops_before_the_next_step() {
        let cpu = Device::Cpu;
        let cfm = Cfm::load(VarBuilder::zeros(DType::F32, &cpu)).unwrap();
        let zeros = |shape: &[usize]| Tensor::zeros(shape, DType::F32, &cpu).unwrap();
        let cancel = Cancel::new();
        cancel.cancel();
        let error = cfm
            .solve(
                &zeros(&[1, MEL_CHANNELS, 6]),
                &zeros(&[1, MEL_CHANNELS, 2]),
                &zeros(&[1, 6, CONDITION_WIDTH]),
                &zeros(&[1, STYLE_WIDTH]),
                &cancel,
            )
            .unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
    }
}
