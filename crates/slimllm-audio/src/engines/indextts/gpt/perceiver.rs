//! Speaker and emotion conditioning from `[1, T, 1024]` speech features.

use candle_core::{Result, Tensor};
use candle_nn::{Linear, Module, VarBuilder};

use super::conformer::ConformerEncoder;

/// Builds speaker latents `[1, 32, 1280]` and the emotion vector `[1, 1280]`.
pub(super) struct UnifiedVoiceConditioner {
    speaker_encoder: ConformerEncoder,
    speaker_resampler: PerceiverResampler,
    emotion_encoder: ConformerEncoder,
    emotion_resampler: PerceiverResampler,
    emovec_layer: Linear,
    emo_layer: Linear,
}

impl UnifiedVoiceConditioner {
    /// Loads the official six-block speaker and four-block emotion conditioning paths.
    pub(super) fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            speaker_encoder: ConformerEncoder::load(vb.pp("conditioning_encoder"), 8, 6, 2048)?,
            speaker_resampler: PerceiverResampler::load(
                vb.pp("perceiver_encoder"),
                1280,
                512,
                32,
                8,
                2,
            )?,
            emotion_encoder: ConformerEncoder::load(vb.pp("emo_conditioning_encoder"), 4, 4, 1024)?,
            emotion_resampler: PerceiverResampler::load(
                vb.pp("emo_perceiver_encoder"),
                1024,
                512,
                1,
                4,
                2,
            )?,
            emovec_layer: candle_nn::linear(1024, 1280, vb.pp("emovec_layer"))?,
            emo_layer: candle_nn::linear(1280, 1280, vb.pp("emo_layer"))?,
        })
    }

    /// Computes speaker latents `[1, 32, 1280]` from normalized speech features `[1, T, 1024]`.
    pub(super) fn speaker_latents(&self, speech_features: &Tensor) -> Result<Tensor> {
        let encoded = self.speaker_encoder.forward(speech_features)?;
        self.speaker_resampler.forward(&encoded)
    }

    /// Computes the emotion vector `[1, 1280]` from `[1, T, 1024]` emotion features.
    pub(super) fn emotion_vector(&self, emotion_features: &Tensor) -> Result<Tensor> {
        let encoded = self.emotion_encoder.forward(emotion_features)?;
        let pooled = self.emotion_resampler.forward(&encoded)?.squeeze(1)?;
        self.emo_layer.forward(&self.emovec_layer.forward(&pooled)?)
    }
}

struct PerceiverResampler {
    context_projection: Linear,
    latents: Tensor,
    layers: Vec<PerceiverLayer>,
    gamma: Tensor,
    dim: usize,
    context_dim: usize,
    latent_count: usize,
}

impl PerceiverResampler {
    fn load(
        vb: VarBuilder<'_>,
        dim: usize,
        context_dim: usize,
        latent_count: usize,
        heads: usize,
        ff_mult: usize,
    ) -> Result<Self> {
        if heads == 0 || !dim.is_multiple_of(heads) {
            candle_core::bail!("IndexTTS Perceiver width {dim} is not divisible by {heads} heads");
        }
        // The reference PerceiverResampler uses dim_head=64 independently of its model width.
        let head_dim = 64;
        let inner_dim = dim * ff_mult * 2 / 3;
        let mut layers = Vec::with_capacity(2);
        for index in 0..2 {
            layers.push(PerceiverLayer::load(
                vb.pp("layers").pp(index.to_string()),
                dim,
                inner_dim,
                heads,
                head_dim,
            )?);
        }
        Ok(Self {
            context_projection: candle_nn::linear(context_dim, dim, vb.pp("proj_context"))?,
            latents: vb.get((latent_count, dim), "latents")?,
            layers,
            gamma: vb.get(dim, "norm.gamma")?,
            dim,
            context_dim,
            latent_count,
        })
    }

    fn forward(&self, context: &Tensor) -> Result<Tensor> {
        let (batch, _, width) = context.dims3()?;
        if width != self.context_dim {
            candle_core::bail!(
                "IndexTTS Perceiver expected context width {}, got {width}",
                self.context_dim
            );
        }
        let context = self.context_projection.forward(context)?;
        let mut latents = self
            .latents
            .unsqueeze(0)?
            .broadcast_as((batch, self.latent_count, self.dim))?
            .contiguous()?;
        for layer in &self.layers {
            let attended = layer.attention.forward(&latents, &context)?;
            latents = latents.broadcast_add(&attended)?;
            let feed_forward = layer.feed_forward.forward(&latents)?;
            latents = latents.broadcast_add(&feed_forward)?;
        }
        let norm = latents
            .sqr()?
            .sum_keepdim(2)?
            .sqrt()?
            .clamp(1e-12, f32::INFINITY)?;
        let normalized = latents
            .broadcast_div(&norm)?
            .affine((self.dim as f64).sqrt(), 0.0)?;
        normalized.broadcast_mul(&self.gamma.reshape((1, 1, self.dim))?)
    }
}

struct PerceiverLayer {
    attention: PerceiverAttention,
    feed_forward: PerceiverFeedForward,
}

impl PerceiverLayer {
    fn load(
        vb: VarBuilder<'_>,
        dim: usize,
        inner_dim: usize,
        heads: usize,
        head_dim: usize,
    ) -> Result<Self> {
        Ok(Self {
            attention: PerceiverAttention::load(vb.pp("0"), dim, heads, head_dim)?,
            feed_forward: PerceiverFeedForward::load(vb.pp("1"), dim, inner_dim)?,
        })
    }
}

struct PerceiverAttention {
    query: Linear,
    key_value: Linear,
    output: Linear,
    heads: usize,
    head_dim: usize,
}

impl PerceiverAttention {
    fn load(vb: VarBuilder<'_>, dim: usize, heads: usize, head_dim: usize) -> Result<Self> {
        Ok(Self {
            query: candle_nn::linear_no_bias(dim, heads * head_dim, vb.pp("to_q"))?,
            key_value: candle_nn::linear_no_bias(dim, heads * head_dim * 2, vb.pp("to_kv"))?,
            output: candle_nn::linear_no_bias(heads * head_dim, dim, vb.pp("to_out"))?,
            heads,
            head_dim,
        })
    }

    fn forward(&self, latents: &Tensor, context: &Tensor) -> Result<Tensor> {
        let (batch, latent_count, _) = latents.dims3()?;
        let frames = context.dim(1)?;
        // The official attention includes the latent queries in the unmasked context.
        let all_context = Tensor::cat(&[latents, context], 1)?;
        let context_len = latent_count + frames;
        let query = self
            .query
            .forward(latents)?
            .reshape((batch, latent_count, self.heads, self.head_dim))?
            .transpose(1, 2)?
            .contiguous()?;
        let key_value = self.key_value.forward(&all_context)?;
        let inner = self.heads * self.head_dim;
        let key = key_value
            .narrow(2, 0, inner)?
            .reshape((batch, context_len, self.heads, self.head_dim))?
            .transpose(1, 2)?
            .contiguous()?;
        let value = key_value
            .narrow(2, inner, inner)?
            .reshape((batch, context_len, self.heads, self.head_dim))?
            .transpose(1, 2)?
            .contiguous()?;
        let scores = query
            .matmul(&key.transpose(2, 3)?.contiguous()?)?
            .affine(1.0 / (self.head_dim as f64).sqrt(), 0.0)?;
        let weights = candle_nn::ops::softmax(&scores, 3)?;
        let attended = weights
            .matmul(&value)?
            .transpose(1, 2)?
            .contiguous()?
            .reshape((batch, latent_count, inner))?;
        self.output.forward(&attended)
    }
}

struct PerceiverFeedForward {
    input: Linear,
    output: Linear,
    dim: usize,
    inner_dim: usize,
}

impl PerceiverFeedForward {
    fn load(vb: VarBuilder<'_>, dim: usize, inner_dim: usize) -> Result<Self> {
        Ok(Self {
            input: candle_nn::linear(dim, inner_dim * 2, vb.pp("0"))?,
            output: candle_nn::linear(inner_dim, dim, vb.pp("2"))?,
            dim,
            inner_dim,
        })
    }

    fn forward(&self, input: &Tensor) -> Result<Tensor> {
        let projected = self.input.forward(input)?;
        let content = projected.narrow(2, 0, self.inner_dim)?;
        let gate = projected
            .narrow(2, self.inner_dim, self.inner_dim)?
            .gelu_erf()?;
        if input.dim(2)? != self.dim {
            candle_core::bail!("IndexTTS Perceiver feed-forward width mismatch");
        }
        self.output.forward(&content.broadcast_mul(&gate)?)
    }
}
