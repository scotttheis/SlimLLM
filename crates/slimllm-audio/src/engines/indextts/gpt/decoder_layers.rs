//! GPT-2 blocks and per-beam key/value cache for `[B, T, 1280]` hidden states.

use candle_core::{Result, Tensor};
use candle_nn::{LayerNorm, Linear, Module, VarBuilder};

const WIDTH: usize = 1280;
const HEADS: usize = 20;
const HEAD_WIDTH: usize = WIDTH / HEADS;
const MLP_WIDTH: usize = WIDTH * 4;

/// A GPT-2 layer cache holding key and value tensors `[beams, 20, cached_T, 64]`.
pub(super) struct LayerKvCache {
    /// Cached attention keys `[beams, 20, cached_T, 64]`.
    pub(super) key: Tensor,
    /// Cached attention values `[beams, 20, cached_T, 64]`.
    pub(super) value: Tensor,
}

/// All 24 layer caches, kept in `[beams, heads, cached_T, head_width]` layout.
pub(super) struct DecoderCache {
    /// Per-layer key/value tensors `[24]`, each shaped `[beams, 20, cached_T, 64]`.
    pub(super) layers: Vec<LayerKvCache>,
}

impl DecoderCache {
    /// Duplicates the prefetched `[1, 20, T, 64]` caches to `[beams, 20, T, 64]`.
    pub(super) fn repeat_beams(&self, beams: usize) -> Result<Self> {
        if beams == 0 || self.layers.is_empty() {
            candle_core::bail!("IndexTTS GPT cache needs at least one beam and one layer");
        }
        let indexes = Tensor::from_vec(vec![0_u32; beams], (beams,), self.layers[0].key.device())?;
        self.select_beams(&indexes)
    }

    /// Selects parent rows from every `[beams, 20, T, 64]` cache for the next beam step.
    pub(super) fn reorder(&mut self, parents: &[usize]) -> Result<()> {
        if parents.is_empty() || self.layers.is_empty() {
            candle_core::bail!("IndexTTS GPT cache cannot reorder an empty beam set");
        }
        let mut indexes = Vec::with_capacity(parents.len());
        for &parent in parents {
            if parent > u32::MAX as usize {
                candle_core::bail!("IndexTTS beam parent index exceeds u32");
            }
            indexes.push(parent as u32);
        }
        let indexes = Tensor::from_vec(indexes, (parents.len(),), self.layers[0].key.device())?;
        let selected = self.select_beams(&indexes)?;
        self.layers = selected.layers;
        Ok(())
    }

    fn select_beams(&self, indexes: &Tensor) -> Result<Self> {
        let mut layers = Vec::with_capacity(self.layers.len());
        for layer in &self.layers {
            layers.push(LayerKvCache {
                key: layer.key.index_select(indexes, 0)?,
                value: layer.value.index_select(indexes, 0)?,
            });
        }
        Ok(Self { layers })
    }
}

/// One GPT-2 decoder block mapping `[B, T, 1280]` to the same shape.
pub(super) struct GptBlock {
    attention: CausalSelfAttention,
    mlp_input: Linear,
    mlp_output: Linear,
    norm_attention: LayerNorm,
    norm_mlp: LayerNorm,
}

impl GptBlock {
    /// Loads one Hugging Face GPT-2 block from `gpt.h.{index}`.
    pub(super) fn load(index: usize, vb: VarBuilder<'_>) -> Result<Self> {
        let layer = vb.pp("h").pp(index.to_string());
        Ok(Self {
            attention: CausalSelfAttention::load(layer.pp("attn"))?,
            mlp_input: load_conv1d_linear(WIDTH, MLP_WIDTH, layer.pp("mlp.c_fc"))?,
            mlp_output: load_conv1d_linear(MLP_WIDTH, WIDTH, layer.pp("mlp.c_proj"))?,
            norm_attention: candle_nn::layer_norm(WIDTH, 1e-5, layer.pp("ln_1"))?,
            norm_mlp: candle_nn::layer_norm(WIDTH, 1e-5, layer.pp("ln_2"))?,
        })
    }

    /// Runs a full causal sequence and returns `[B, T, 1280]` without retaining its cache.
    pub(super) fn forward_full(&self, input: &Tensor, causal_mask: &Tensor) -> Result<Tensor> {
        let (attention, _) = self.forward(input, None, Some(causal_mask))?;
        Ok(attention)
    }

    /// Runs a prefill sequence and returns hidden states `[B, T, 1280]` plus its K/V cache.
    pub(super) fn forward_prefill(
        &self,
        input: &Tensor,
        causal_mask: &Tensor,
    ) -> Result<(Tensor, LayerKvCache)> {
        let (hidden, cache) = self.forward(input, None, Some(causal_mask))?;
        Ok((hidden, cache))
    }

    /// Runs one `[B, 1, 1280]` token against a cache and appends its new keys and values.
    pub(super) fn forward_step(
        &self,
        input: &Tensor,
        cache: &LayerKvCache,
        attention_mask: &Tensor,
    ) -> Result<(Tensor, LayerKvCache)> {
        let (hidden, cache) = self.forward(input, Some(cache), Some(attention_mask))?;
        Ok((hidden, cache))
    }

    fn forward(
        &self,
        input: &Tensor,
        past: Option<&LayerKvCache>,
        causal_mask: Option<&Tensor>,
    ) -> Result<(Tensor, LayerKvCache)> {
        let normalized = self.norm_attention.forward(input)?;
        let (attention, cache) = self.attention.forward(&normalized, past, causal_mask)?;
        let hidden = input.broadcast_add(&attention)?;
        let normalized = self.norm_mlp.forward(&hidden)?;
        let expanded = self.mlp_input.forward(&normalized)?;
        let activated = gelu_new(&expanded)?;
        let projected = self.mlp_output.forward(&activated)?;
        Ok((hidden.broadcast_add(&projected)?, cache))
    }
}

struct CausalSelfAttention {
    qkv: Linear,
    output: Linear,
}

impl CausalSelfAttention {
    fn load(vb: VarBuilder<'_>) -> Result<Self> {
        Ok(Self {
            qkv: load_conv1d_linear(WIDTH, WIDTH * 3, vb.pp("c_attn"))?,
            output: load_conv1d_linear(WIDTH, WIDTH, vb.pp("c_proj"))?,
        })
    }

    fn forward(
        &self,
        input: &Tensor,
        past: Option<&LayerKvCache>,
        causal_mask: Option<&Tensor>,
    ) -> Result<(Tensor, LayerKvCache)> {
        let (batch, frames, _) = input.dims3()?;
        let qkv = self.qkv.forward(input)?;
        let query = qkv.narrow(2, 0, WIDTH)?;
        let current_key = qkv.narrow(2, WIDTH, WIDTH)?;
        let current_value = qkv.narrow(2, WIDTH * 2, WIDTH)?;
        let shape = (batch, frames, HEADS, HEAD_WIDTH);
        let query = query.reshape(shape)?.transpose(1, 2)?.contiguous()?;
        let current_key = current_key.reshape(shape)?.transpose(1, 2)?.contiguous()?;
        let current_value = current_value
            .reshape(shape)?
            .transpose(1, 2)?
            .contiguous()?;
        let (key, value) = match past {
            Some(cache) => (
                Tensor::cat(&[&cache.key, &current_key], 2)?,
                Tensor::cat(&[&cache.value, &current_value], 2)?,
            ),
            None => (current_key, current_value),
        };
        let mut scores = query
            .matmul(&key.transpose(2, 3)?.contiguous()?)?
            .affine(1.0 / (HEAD_WIDTH as f64).sqrt(), 0.0)?;
        if let Some(mask) = causal_mask {
            scores = scores.broadcast_add(mask)?;
        }
        let weights = candle_nn::ops::softmax(&scores, 3)?.to_dtype(value.dtype())?;
        let context = weights
            .matmul(&value)?
            .transpose(1, 2)?
            .contiguous()?
            .reshape((batch, frames, WIDTH))?;
        Ok((self.output.forward(&context)?, LayerKvCache { key, value }))
    }
}

fn load_conv1d_linear(input: usize, output: usize, vb: VarBuilder<'_>) -> Result<Linear> {
    // Hugging Face Conv1D stores [input, output], while Candle Linear stores [output, input].
    let weight = vb
        .get((input, output), "weight")?
        .transpose(0, 1)?
        .contiguous()?;
    let bias = vb.get(output, "bias")?;
    Ok(Linear::new(weight, Some(bias)))
}

fn gelu_new(input: &Tensor) -> Result<Tensor> {
    let cubic = input.sqr()?.broadcast_mul(input)?.affine(0.044715, 0.0)?;
    let argument = input
        .broadcast_add(&cubic)?
        .affine(0.797_884_560_802_865_4, 0.0)?;
    let gate = argument.tanh()?.affine(1.0, 1.0)?;
    input.broadcast_mul(&gate)?.affine(0.5, 0.0)
}
