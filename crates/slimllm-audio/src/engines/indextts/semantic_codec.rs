//! RepCodec Vocos encoder and factorized codebook for `[1, T, 1024]` speech features.

use candle_core::{Device, Result, Tensor};
use candle_nn::{Conv1d, Conv1dConfig, Embedding, LayerNorm, Linear, Module, VarBuilder};

use super::weights::{fold_weight_norm, open_safetensors};
use super::{Paths, engine_error};
use crate::error::AudioError;

const FEATURE_WIDTH: usize = 1024;
const VQ_WIDTH: usize = 8;
const CODEBOOK_SIZE: usize = 8192;
const BACKBONE_WIDTH: usize = 384;
const BACKBONE_HIDDEN: usize = 2048;
const BACKBONE_BLOCKS: usize = 12;

/// RepCodec outputs from `[1, T, 1024]`: indices `[1, T]` and quantized `S_ref [1, T, 1024]`.
pub(crate) struct CodecOutput {
    /// Factorized VQ codebook indices `[1, T]`.
    pub(crate) indices: Tensor,
    /// Continuous quantized reference features `S_ref [1, T, 1024]`.
    pub(crate) s_ref: Tensor,
}

/// MaskGCT RepCodec encoder used by IndexTTS-2 clip conditioning.
pub(crate) struct SemanticCodec {
    backbone: VocosBackbone,
    feature_projection: Linear,
    input_projection: Conv1d,
    vq: SemanticVq,
}

/// Persistent factorized codebook used to map generated GPT ids to S2Mel embeddings.
pub(crate) struct SemanticVq {
    output_projection: Conv1d,
    codebook: Embedding,
}

struct VocosBackbone {
    embedding: Conv1d,
    input_norm: LayerNorm,
    blocks: Vec<ConvNeXtBlock>,
    final_norm: LayerNorm,
}

struct ConvNeXtBlock {
    depthwise: Conv1d,
    norm: LayerNorm,
    pointwise_in: Linear,
    pointwise_out: Linear,
    gamma: Tensor,
}

impl SemanticCodec {
    /// Loads the encoder and one factorized VQ from the converted RepCodec checkpoint.
    pub(crate) fn load(paths: &Paths, device: &Device) -> std::result::Result<Self, AudioError> {
        let vb = open_safetensors(&paths.codec_weights(), device)
            .map_err(|error| engine_error("semantic codec weights", error))?;
        let encoder = vb.pp("encoder");
        let backbone_vb = encoder.pp("0");
        let backbone = VocosBackbone::load(backbone_vb)
            .map_err(|error| engine_error("semantic codec Vocos backbone", error))?;
        let feature_projection = candle_nn::linear(BACKBONE_WIDTH, FEATURE_WIDTH, encoder.pp("1"))
            .map_err(|error| engine_error("semantic codec feature projection", error))?;
        let quantizer = vb.pp("quantizer.quantizers.0");
        let input_projection = folded_conv(
            1024,
            VQ_WIDTH,
            1,
            Conv1dConfig::default(),
            quantizer.pp("in_project"),
        )?;
        let vq = SemanticVq::load_from_builder(quantizer)?;
        Ok(Self {
            backbone,
            feature_projection,
            input_projection,
            vq,
        })
    }

    /// Quantizes speaker features `[1, T, 1024]` into `[1, T]` codes and `S_ref [1, T, 1024]`.
    pub(crate) fn quantize(
        &self,
        speaker_features: &Tensor,
    ) -> std::result::Result<CodecOutput, AudioError> {
        let (_, frames, _) = speaker_features
            .dims3()
            .map_err(|error| engine_error("semantic codec input shape", error))?;
        let distances = self.quantization_distances(speaker_features)?;
        let indices = distances
            .affine(-1.0, 0.0)
            .and_then(|value| value.argmax(1))
            .and_then(|value| value.reshape((1, frames)))
            .map_err(|error| engine_error("semantic codec indices", error))?;
        let quantized = self
            .vq
            .codebook
            .forward(&indices)
            .and_then(|value| value.transpose(1, 2))
            .and_then(|value| self.vq.output_projection.forward(&value))
            .and_then(|value| value.transpose(1, 2))
            .map_err(|error| engine_error("semantic codec S_ref", error))?;
        Ok(CodecOutput {
            indices,
            s_ref: quantized,
        })
    }

    /// Computes `[T, 8192]` Euclidean distances for the factorized latent of `[1,T,1024]`.
    pub(crate) fn quantization_distances(
        &self,
        speaker_features: &Tensor,
    ) -> std::result::Result<Tensor, AudioError> {
        let encoded_features = self.encoder_features(speaker_features)?;
        self.quantization_distances_from_encoder_features(&encoded_features)
    }

    /// Computes `[T, 8192]` codebook distances from encoder features `[1, 1024, T]`.
    pub(crate) fn quantization_distances_from_encoder_features(
        &self,
        encoded_features: &Tensor,
    ) -> std::result::Result<Tensor, AudioError> {
        let (batch, width, _) = encoded_features
            .dims3()
            .map_err(|error| engine_error("semantic codec encoded shape", error))?;
        if batch != 1 || width != FEATURE_WIDTH {
            return Err(AudioError::Engine(format!(
                "IndexTTS semantic codec expects encoder features [1, {FEATURE_WIDTH}, T], got {:?}",
                encoded_features.dims()
            )));
        }
        let encoded = self
            .input_projection
            .forward(encoded_features)
            .and_then(|value| value.transpose(1, 2))
            .map_err(|error| engine_error("semantic codec encoder", error))?;
        let (batch, frames, width) = encoded
            .dims3()
            .map_err(|error| engine_error("semantic codec latent shape", error))?;
        if batch != 1 || width != VQ_WIDTH {
            return Err(AudioError::Engine(format!(
                "IndexTTS semantic codec expects latent [1, T, {VQ_WIDTH}], got {:?}",
                encoded.dims()
            )));
        }
        let encoded_normalized = l2_normalize_last(&encoded)
            .map_err(|error| engine_error("semantic codec input normalization", error))?;
        let codebook_normalized = l2_normalize_last(self.vq.codebook.embeddings())
            .map_err(|error| engine_error("semantic codec codebook normalization", error))?;
        let encoded_flat = encoded_normalized
            .reshape((frames, VQ_WIDTH))
            .map_err(|error| engine_error("semantic codec distance input", error))?;
        let codebook_norm = codebook_normalized
            .sqr()
            .and_then(|value| value.sum_keepdim(1))
            .and_then(|value| value.reshape((1, CODEBOOK_SIZE)))
            .map_err(|error| engine_error("semantic codec codebook norms", error))?;
        let distances = encoded_flat
            .sqr()
            .and_then(|value| value.sum_keepdim(1))
            .and_then(|encoded_norm| {
                encoded_flat
                    .matmul(&codebook_normalized.transpose(0, 1)?)
                    .and_then(|similarities| similarities.affine(-2.0, 0.0))
                    .and_then(|inner| encoded_norm.broadcast_add(&inner))
            })
            .and_then(|value| value.broadcast_add(&codebook_norm))
            .map_err(|error| engine_error("semantic codec distances", error))?;
        Ok(distances)
    }

    /// Encodes speaker features `[1, T, 1024]` into factorized-codec inputs `[1, 1024, T]`.
    pub(crate) fn encoder_features(
        &self,
        speaker_features: &Tensor,
    ) -> std::result::Result<Tensor, AudioError> {
        let (batch, frames, width) = speaker_features
            .dims3()
            .map_err(|error| engine_error("semantic codec input shape", error))?;
        if batch != 1 || frames == 0 || width != FEATURE_WIDTH {
            return Err(AudioError::Engine(format!(
                "IndexTTS semantic codec expects [1, T>0, {FEATURE_WIDTH}], got {:?}",
                speaker_features.dims()
            )));
        }
        self.backbone
            .forward(
                &speaker_features
                    .transpose(1, 2)
                    .map_err(|error| engine_error("semantic codec input transpose", error))?,
            )
            .and_then(|value| self.feature_projection.forward(&value))
            .and_then(|value| value.transpose(1, 2))
            .map_err(|error| engine_error("semantic codec features", error))
    }

    /// Looks up `[1, T]` codes and returns projected quantized embeddings `[1, 1024, T]`.
    pub(crate) fn vq2emb(&self, indices: &Tensor) -> std::result::Result<Tensor, AudioError> {
        let (batch, frames) = indices
            .dims2()
            .map_err(|error| engine_error("semantic codec code shape", error))?;
        self.vq
            .vq2emb(indices)
            .map_err(|error| engine_error("semantic codec code lookup", error))
            .and_then(|value| {
                let actual = value
                    .dims3()
                    .map_err(|error| engine_error("semantic codec lookup shape", error))?;
                if actual != (batch, FEATURE_WIDTH, frames) {
                    return Err(AudioError::Engine(format!(
                        "semantic codec lookup expected [B, {FEATURE_WIDTH}, T], got {actual:?}"
                    )));
                }
                Ok(value)
            })
    }
}

impl SemanticVq {
    /// Loads only the codebook and output projection, without the clip-only Vocos encoder.
    pub(crate) fn load(paths: &Paths, device: &Device) -> std::result::Result<Self, AudioError> {
        let vb = open_safetensors(&paths.codec_weights(), device)
            .map_err(|error| engine_error("semantic codec weights", error))?;
        Self::load_from_builder(vb.pp("quantizer.quantizers.0"))
    }

    fn load_from_builder(vb: VarBuilder<'_>) -> std::result::Result<Self, AudioError> {
        let output_projection = folded_conv(
            VQ_WIDTH,
            FEATURE_WIDTH,
            1,
            Conv1dConfig::default(),
            vb.pp("out_project"),
        )?;
        let codebook = candle_nn::embedding(CODEBOOK_SIZE, VQ_WIDTH, vb.pp("codebook"))
            .map_err(|error| engine_error("semantic codec codebook", error))?;
        Ok(Self {
            output_projection,
            codebook,
        })
    }

    /// Maps generated ids `[1,N]` to projected embeddings `[1,1024,N]`.
    pub(crate) fn vq2emb(&self, indices: &Tensor) -> std::result::Result<Tensor, AudioError> {
        let (batch, frames) = indices
            .dims2()
            .map_err(|error| engine_error("semantic codec code shape", error))?;
        let output = self
            .codebook
            .forward(indices)
            .and_then(|value| value.transpose(1, 2))
            .and_then(|value| self.output_projection.forward(&value))
            .map_err(|error| engine_error("semantic codec code lookup", error))?;
        let actual = output
            .dims3()
            .map_err(|error| engine_error("semantic codec lookup shape", error))?;
        if actual != (batch, FEATURE_WIDTH, frames) {
            return Err(AudioError::Engine(format!(
                "semantic codec lookup expected [B, {FEATURE_WIDTH}, T], got {actual:?}"
            )));
        }
        Ok(output)
    }
}

impl VocosBackbone {
    fn load(vb: VarBuilder<'_>) -> std::result::Result<Self, AudioError> {
        let embedding = candle_nn::conv1d(
            FEATURE_WIDTH,
            BACKBONE_WIDTH,
            7,
            Conv1dConfig {
                padding: 3,
                ..Default::default()
            },
            vb.pp("embed"),
        )
        .map_err(|error| engine_error("semantic codec embedding convolution", error))?;
        let blocks = (0..BACKBONE_BLOCKS)
            .map(|index| ConvNeXtBlock::load(vb.pp("convnext").pp(index.to_string())))
            .collect::<Result<Vec<_>>>()
            .map_err(|error| engine_error("semantic codec ConvNeXt blocks", error))?;
        Ok(Self {
            embedding,
            input_norm: candle_nn::layer_norm(BACKBONE_WIDTH, 1e-6, vb.pp("norm"))
                .map_err(|error| engine_error("semantic codec input norm", error))?,
            blocks,
            final_norm: candle_nn::layer_norm(BACKBONE_WIDTH, 1e-6, vb.pp("final_layer_norm"))
                .map_err(|error| engine_error("semantic codec final norm", error))?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let mut hidden = self.embedding.forward(input)?;
        hidden = self
            .input_norm
            .forward(&hidden.transpose(1, 2)?)?
            .transpose(1, 2)?;
        for block in &self.blocks {
            hidden = block.forward(&hidden)?;
        }
        self.final_norm.forward(&hidden.transpose(1, 2)?)
    }
}

impl ConvNeXtBlock {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        let depthwise = candle_nn::conv1d(
            BACKBONE_WIDTH,
            BACKBONE_WIDTH,
            7,
            Conv1dConfig {
                padding: 3,
                groups: BACKBONE_WIDTH,
                ..Default::default()
            },
            vb.pp("dwconv"),
        )?;
        Ok(Self {
            depthwise,
            norm: candle_nn::layer_norm(BACKBONE_WIDTH, 1e-6, vb.pp("norm"))?,
            pointwise_in: candle_nn::linear(BACKBONE_WIDTH, BACKBONE_HIDDEN, vb.pp("pwconv1"))?,
            pointwise_out: candle_nn::linear(BACKBONE_HIDDEN, BACKBONE_WIDTH, vb.pp("pwconv2"))?,
            gamma: vb.get(BACKBONE_WIDTH, "gamma")?,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let residual = input;
        let hidden = self.depthwise.forward(input)?.transpose(1, 2)?;
        let hidden = self.norm.forward(&hidden)?;
        let hidden = self.pointwise_in.forward(&hidden)?.gelu_erf()?;
        let hidden = self.pointwise_out.forward(&hidden)?;
        let gamma = self.gamma.reshape((1, 1, BACKBONE_WIDTH))?;
        let hidden = hidden.broadcast_mul(&gamma)?.transpose(1, 2)?;
        hidden + residual
    }
}

fn folded_conv(
    input: usize,
    output: usize,
    kernel: usize,
    config: Conv1dConfig,
    vb: VarBuilder<'_>,
) -> std::result::Result<Conv1d, AudioError> {
    let weight_v = vb
        .get((output, input, kernel), "weight_v")
        .map_err(|error| engine_error("weight norm direction", error))?;
    let weight_g = vb
        .get((output, 1, 1), "weight_g")
        .map_err(|error| engine_error("weight norm magnitude", error))?;
    let weight = fold_weight_norm(&weight_v, &weight_g, 0)
        .map_err(|error| engine_error("weight norm folding", error))?;
    let bias = vb
        .get(output, "bias")
        .map_err(|error| engine_error("weight norm bias", error))?;
    Ok(Conv1d::new(weight, Some(bias), config))
}

fn l2_normalize_last(input: &Tensor) -> Result<Tensor> {
    let axis = input.rank() - 1;
    let norm = input
        .sqr()?
        .sum_keepdim(axis)?
        .sqrt()?
        .clamp(1e-12, f32::INFINITY)?;
    input.broadcast_div(&norm)
}
