//! CAMPPlus speaker-style embedding from 16 kHz mono clip audio.

use candle_core::{Device, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, Module};

use super::campplus_layers::{BatchNorm1d, CamDenseBlock, ConvNormRelu, Fcm, Transit};
use super::fbank::kaldi_fbank;
use super::weights::open_safetensors;
use super::{Paths, engine_error};
use crate::error::AudioError;

const FCM_WIDTH: usize = 320;
const DENSE_WIDTH: usize = 512;
const EMBEDDING_WIDTH: usize = 192;

/// CAMPPlus speaker style vector `[1, 192]` computed from 16 kHz mono audio `[N]`.
pub(crate) struct CampPlus {
    fcm: Fcm,
    tdnn: ConvNormRelu,
    blocks: Vec<CamDenseBlock>,
    transitions: Vec<Transit>,
    output_norm: BatchNorm1d,
    embedding: Conv1d,
    embedding_norm: BatchNorm1d,
    device: Device,
}

impl CampPlus {
    /// Loads the converted CAMPPlus checkpoint in evaluation mode on `device`.
    pub(crate) fn load(paths: &Paths, device: &Device) -> std::result::Result<Self, AudioError> {
        let vb = open_safetensors(&paths.campplus_weights(), device)
            .map_err(|error| engine_error("CAMPPlus weights", error))?;
        let xvector = vb.pp("xvector");
        let block_specs = [
            (12_usize, 128_usize, 512_usize, 1_usize),
            (24, 256, 1024, 2),
            (16, 512, 1024, 2),
        ];
        let mut blocks = Vec::with_capacity(3);
        let mut transitions = Vec::with_capacity(3);
        for (index, (count, input, dense_channels, dilation)) in block_specs.into_iter().enumerate()
        {
            blocks.push(
                CamDenseBlock::load(
                    count,
                    input,
                    32,
                    128,
                    3,
                    dilation,
                    xvector.pp(format!("block{}", index + 1)),
                )
                .map_err(|error| engine_error("CAMPPlus dense block", error))?,
            );
            transitions.push(
                Transit::load(
                    dense_channels,
                    dense_channels / 2,
                    xvector.pp(format!("transit{}", index + 1)),
                )
                .map_err(|error| engine_error("CAMPPlus transition", error))?,
            );
        }
        let embedding = candle_nn::conv1d_no_bias(
            DENSE_WIDTH * 2,
            EMBEDDING_WIDTH,
            1,
            Conv1dConfig::default(),
            xvector.pp("dense.linear"),
        )
        .map_err(|error| engine_error("CAMPPlus embedding", error))?;
        Ok(Self {
            fcm: Fcm::load(vb.pp("head")).map_err(|error| engine_error("CAMPPlus FCM", error))?,
            tdnn: ConvNormRelu::load(FCM_WIDTH, 128, 5, 2, 2, 1, xvector.pp("tdnn"))
                .map_err(|error| engine_error("CAMPPlus TDNN", error))?,
            blocks,
            transitions,
            output_norm: BatchNorm1d::load(512, true, xvector.pp("out_nonlinear.batchnorm"))
                .map_err(|error| engine_error("CAMPPlus output norm", error))?,
            embedding,
            embedding_norm: BatchNorm1d::load(
                EMBEDDING_WIDTH,
                false,
                xvector.pp("dense.nonlinear.batchnorm"),
            )
            .map_err(|error| engine_error("CAMPPlus embedding norm", error))?,
            device: device.clone(),
        })
    }

    /// Computes the style `[1, 192]` using time-centered Kaldi fbank `[T, 80]`.
    pub(crate) fn encode(&self, audio_16k: &[f32]) -> std::result::Result<Tensor, AudioError> {
        let fbank = kaldi_fbank(audio_16k).and_then(|value| {
            value
                .to_device(&self.device)
                .map_err(|error| engine_error("CAMPPlus fbank device", error))
        })?;
        self.encode_fbank(&fbank)
    }

    /// Computes style `[1, 192]` from mono fbank frames `[T, 80]`.
    pub(crate) fn encode_fbank(&self, fbank: &Tensor) -> std::result::Result<Tensor, AudioError> {
        let (frames, bins) = fbank
            .dims2()
            .map_err(|error| engine_error("CAMPPlus fbank shape", error))?;
        if frames < 2 || bins != 80 {
            return Err(AudioError::Engine(format!(
                "IndexTTS CAMPPlus expects fbank [T>=2, 80], got {:?}",
                fbank.dims()
            )));
        }
        let centered = fbank
            .broadcast_sub(
                &fbank
                    .mean_keepdim(0)
                    .map_err(|error| engine_error("CAMPPlus fbank mean", error))?,
            )
            .and_then(|value| value.reshape((1, frames, bins)))
            .map_err(|error| engine_error("CAMPPlus fbank centering", error))?;
        let mut hidden = self
            .fcm
            .forward(&centered)
            .and_then(|value| self.tdnn.forward(&value))
            .map_err(|error| engine_error("CAMPPlus FCM/TDNN", error))?;
        for (block, transition) in self.blocks.iter().zip(&self.transitions) {
            hidden = block
                .forward(&hidden)
                .and_then(|value| transition.forward(&value))
                .map_err(|error| engine_error("CAMPPlus dense stack", error))?;
        }
        hidden = self
            .output_norm
            .forward(&hidden)
            .and_then(|value| value.relu())
            .map_err(|error| engine_error("CAMPPlus output activation", error))?;
        let frames = hidden
            .dim(2)
            .map_err(|error| engine_error("CAMPPlus pooling", error))?;
        let mean = hidden
            .mean_keepdim(2)
            .map_err(|error| engine_error("CAMPPlus pooling mean", error))?;
        let standard_deviation = hidden
            .broadcast_sub(&mean)
            .and_then(|value| value.sqr())
            .and_then(|value| value.sum_keepdim(2))
            .and_then(|value| value.affine(1.0 / (frames - 1) as f64, 0.0))
            .and_then(|value| value.sqrt())
            .map_err(|error| engine_error("CAMPPlus pooling variance", error))?;
        let pooled_mean = mean
            .squeeze(2)
            .map_err(|error| engine_error("CAMPPlus pooling mean shape", error))?;
        let pooled_std = standard_deviation
            .squeeze(2)
            .map_err(|error| engine_error("CAMPPlus pooling std shape", error))?;
        let pooled = Tensor::cat(&[pooled_mean, pooled_std], 1)
            .map_err(|error| engine_error("CAMPPlus statistics pooling", error))?;
        let pooled = pooled
            .unsqueeze(2)
            .map_err(|error| engine_error("CAMPPlus embedding input shape", error))?;
        self.embedding
            .forward(&pooled)
            .and_then(|value| self.embedding_norm.forward(&value))
            .and_then(|value| value.squeeze(2))
            .map_err(|error| engine_error("CAMPPlus style", error))
    }
}
