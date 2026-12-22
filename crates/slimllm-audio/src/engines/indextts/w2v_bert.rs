//! Wav2Vec2-BERT 2.0 feature projection, 17 conformer layers and clip normalization.

use candle_core::{Device, Tensor};
use candle_nn::{LayerNorm, Linear, Module};
use serde::Deserialize;

use super::w2v_bert_layers::{BertLayer, relative_position_buckets};
use super::weights::open_safetensors;
use super::{Paths, engine_error, require_file};
use crate::error::AudioError;

const INPUT_WIDTH: usize = 160;
const MODEL_WIDTH: usize = 1024;
const ENCODER_LAYERS: usize = 17;
const LAYER_NORM_EPS: f64 = 1e-5;

/// Wav2Vec2-BERT outputs used for parity and clip conditioning, each `[1, T, 1024]`.
pub(crate) struct W2vBertOutput {
    /// Feature projection output at hidden state index 0, `[1, T, 1024]`.
    pub(crate) hidden_states: Vec<Tensor>,
    /// Hidden state index 17 normalized by the converted `[1024]` mean and variance.
    pub(crate) speaker_features: Tensor,
}

/// The first 17 Wav2Vec2-BERT 2.0 layers needed for IndexTTS clip features.
pub(crate) struct Wav2Vec2Bert {
    input_norm: LayerNorm,
    input_projection: Linear,
    layers: Vec<BertLayer>,
    mean: Tensor,
    standard_deviation: Tensor,
    device: Device,
}

#[derive(Deserialize)]
struct Config {
    feature_projection_input_dim: usize,
    hidden_size: usize,
    num_attention_heads: usize,
    num_hidden_layers: usize,
    left_max_position_embeddings: usize,
    right_max_position_embeddings: usize,
    conv_depthwise_kernel_size: usize,
    position_embeddings_type: String,
}

impl Wav2Vec2Bert {
    /// Loads config, 17 of 24 encoder layers and `[1024]` normalization statistics.
    pub(crate) fn load(paths: &Paths, device: &Device) -> std::result::Result<Self, AudioError> {
        let model_path = paths.w2v_weights();
        let config_path = model_path.with_file_name("config.json");
        require_file(&config_path)?;
        let config: Config = serde_json::from_reader(std::fs::File::open(&config_path)?)
            .map_err(|error| engine_error("w2v-BERT config", error))?;
        if config.feature_projection_input_dim != INPUT_WIDTH
            || config.hidden_size != MODEL_WIDTH
            || config.num_attention_heads != 16
            || config.num_hidden_layers < ENCODER_LAYERS
            || config.left_max_position_embeddings != 64
            || config.right_max_position_embeddings != 8
            || config.conv_depthwise_kernel_size != 31
            || config.position_embeddings_type != "relative_key"
        {
            return Err(AudioError::Engine(
                "IndexTTS w2v-BERT config does not match the 160/1024 relative-key encoder".into(),
            ));
        }

        let weights = open_safetensors(&model_path, device)?;
        let projection = weights.pp("feature_projection");
        let layers = (0..ENCODER_LAYERS)
            .map(|index| BertLayer::load(index, weights.clone()))
            .collect::<candle_core::Result<Vec<_>>>()
            .map_err(|error| engine_error("w2v-BERT layers", error))?;
        let stats = open_safetensors(&paths.feature_stats(), device)?;
        let mean = stats
            .get(MODEL_WIDTH, "mean")
            .map_err(|error| engine_error("w2v-BERT mean", error))?;
        let variance = stats
            .get(MODEL_WIDTH, "var")
            .map_err(|error| engine_error("w2v-BERT variance", error))?;
        let standard_deviation = variance
            .sqrt()
            .map_err(|error| engine_error("w2v-BERT variance", error))?;

        Ok(Self {
            input_norm: candle_nn::layer_norm(
                INPUT_WIDTH,
                LAYER_NORM_EPS,
                projection.pp("layer_norm"),
            )
            .map_err(|error| engine_error("w2v-BERT projection norm", error))?,
            input_projection: candle_nn::linear(
                INPUT_WIDTH,
                MODEL_WIDTH,
                projection.pp("projection"),
            )
            .map_err(|error| engine_error("w2v-BERT projection", error))?,
            layers,
            mean,
            standard_deviation,
            device: device.clone(),
        })
    }

    /// Computes hidden states `[1, T, 1024]` and normalized speaker features `[1, T, 1024]`.
    pub(crate) fn forward(
        &self,
        input_features: &Tensor,
    ) -> std::result::Result<W2vBertOutput, AudioError> {
        let (batch, frames, width) = input_features
            .dims3()
            .map_err(|error| engine_error("w2v-BERT input shape", error))?;
        if batch != 1 || width != INPUT_WIDTH {
            return Err(AudioError::Engine(format!(
                "IndexTTS w2v-BERT expects input [1, frames, {INPUT_WIDTH}], got {:?}",
                input_features.dims()
            )));
        }
        let mut hidden = self
            .input_projection
            .forward(
                &self
                    .input_norm
                    .forward(input_features)
                    .map_err(|error| engine_error("w2v-BERT input normalization", error))?,
            )
            .map_err(|error| engine_error("w2v-BERT input projection", error))?;
        let relative = relative_position_buckets(frames, frames, &self.device)
            .map_err(|error| engine_error("w2v-BERT relative positions", error))?;
        let mut hidden_states = Vec::with_capacity(ENCODER_LAYERS + 1);
        hidden_states.push(hidden.clone());
        for layer in &self.layers {
            hidden = layer
                .forward(&hidden, &relative)
                .map_err(|error| engine_error("w2v-BERT conformer", error))?;
            hidden_states.push(hidden.clone());
        }
        let mean = self
            .mean
            .reshape((1, 1, MODEL_WIDTH))
            .map_err(|error| engine_error("w2v-BERT mean reshape", error))?;
        let standard_deviation = self
            .standard_deviation
            .reshape((1, 1, MODEL_WIDTH))
            .map_err(|error| engine_error("w2v-BERT variance reshape", error))?;
        let speaker_features = hidden
            .broadcast_sub(&mean)
            .and_then(|value| value.broadcast_div(&standard_deviation))
            .map_err(|error| engine_error("w2v-BERT feature normalization", error))?;
        Ok(W2vBertOutput {
            hidden_states,
            speaker_features,
        })
    }
}
