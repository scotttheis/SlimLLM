//! Continuous S2Mel length regulation from `[1, T, 1024]` to `[1, M, 512]`.

use candle_core::{Result, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, GroupNorm, Linear, Module, VarBuilder};

use crate::error::AudioError;

use super::super::weights::open_safetensors;
use super::super::{Paths, engine_error};

const INPUT_WIDTH: usize = 1024;
const WIDTH: usize = 512;
const NORMALIZATION_EPS: f64 = 1e-5;

/// S2Mel regulator mapping semantic features `[1, T, 1024]` to prompt features `[1, M, 512]`.
pub(crate) struct LengthRegulator {
    content_projection: Linear,
    blocks: Vec<RegulatorBlock>,
    output: Conv1d,
}

struct RegulatorBlock {
    convolution: Conv1d,
    normalization: GroupNorm,
}

impl LengthRegulator {
    /// Loads the continuous-input regulator from configured S2Mel weights for `[1,T,1024]` inputs.
    pub(crate) fn load(
        paths: &Paths,
        device: &candle_core::Device,
    ) -> std::result::Result<Self, AudioError> {
        let builder = open_safetensors(&paths.s2mel_weights(), device)
            .map_err(|error| engine_error("length regulator weights", error))?
            .pp("net.length_regulator");
        Self::load_from_builder(builder)
    }

    /// Loads regulator tensors under `net.length_regulator` for semantic input `[1,T,1024]`.
    pub(super) fn load_from_builder(
        builder: VarBuilder<'_>,
    ) -> std::result::Result<Self, AudioError> {
        let content_projection =
            candle_nn::linear(INPUT_WIDTH, WIDTH, builder.pp("content_in_proj"))
                .map_err(|error| engine_error("length regulator projection", error))?;
        let mut blocks = Vec::with_capacity(4);
        for index in [0_usize, 3, 6, 9] {
            blocks.push(RegulatorBlock {
                convolution: candle_nn::conv1d(
                    WIDTH,
                    WIDTH,
                    3,
                    Conv1dConfig {
                        padding: 1,
                        ..Default::default()
                    },
                    builder.pp(format!("model.{index}")),
                )
                .map_err(|error| engine_error("length regulator convolution", error))?,
                normalization: candle_nn::group_norm(
                    1,
                    WIDTH,
                    NORMALIZATION_EPS,
                    builder.pp(format!("model.{}", index + 1)),
                )
                .map_err(|error| engine_error("length regulator normalization", error))?,
            });
        }
        let output = candle_nn::conv1d(
            WIDTH,
            WIDTH,
            1,
            Conv1dConfig::default(),
            builder.pp("model.12"),
        )
        .map_err(|error| engine_error("length regulator output", error))?;
        Ok(Self {
            content_projection,
            blocks,
            output,
        })
    }

    /// Projects, nearest-resizes, and filters S_ref `[1,T,1024]` for a mel length `M`.
    pub(crate) fn forward(
        &self,
        s_ref: &Tensor,
        mel_frames: usize,
    ) -> std::result::Result<Tensor, AudioError> {
        let (batch, source_frames, width) = s_ref
            .dims3()
            .map_err(|error| engine_error("length regulator input shape", error))?;
        if batch != 1 || width != INPUT_WIDTH || source_frames == 0 || mel_frames == 0 {
            return Err(AudioError::Engine(format!(
                "IndexTTS length regulator expects [1, T>0, {INPUT_WIDTH}] and M>0, got {:?}, M={mel_frames}",
                s_ref.dims()
            )));
        }
        let hidden = self
            .content_projection
            .forward(s_ref)
            .and_then(|value| value.transpose(1, 2))
            .and_then(|value| nearest_resize(&value, mel_frames))
            .map_err(|error| engine_error("length regulator resize", error))?;
        let mut hidden = hidden;
        for block in &self.blocks {
            hidden = block
                .convolution
                .forward(&hidden)
                .and_then(|value| block.normalization.forward(&value))
                .and_then(|value| candle_nn::ops::mish(&value))
                .map_err(|error| engine_error("length regulator block", error))?;
        }
        self.output
            .forward(&hidden)
            .and_then(|value| value.transpose(1, 2))
            .map_err(|error| engine_error("length regulator output", error))
    }
}

fn nearest_resize(input: &Tensor, target_frames: usize) -> Result<Tensor> {
    let (_, _, source_frames) = input.dims3()?;
    if source_frames == 0 || target_frames == 0 {
        candle_core::bail!("nearest resize requires positive source and target frame counts");
    }
    let indexes = (0..target_frames)
        .map(|index| ((index * source_frames) / target_frames) as u32)
        .collect::<Vec<_>>();
    let indexes = Tensor::from_vec(indexes, target_frames, input.device())?;
    input.contiguous()?.index_select(&indexes, 2)
}
