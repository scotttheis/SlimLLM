//! UnifiedVoice GPT-2 embeddings, causal decoder, KV cache, and latent pass.

use candle_core::{DType, Device, Result, Tensor};
use candle_nn::{Embedding, LayerNorm, Linear, Module, VarBuilder};

use super::decoder_layers::{DecoderCache, GptBlock, LayerKvCache};

const WIDTH: usize = 1280;
const LAYERS: usize = 24;
const MEL_HEAD_SIZE: usize = 8194;
const MEL_START: u32 = 8192;
const MEL_STOP: u32 = 8193;
const TEXT_START: u32 = 0;
const TEXT_STOP: u32 = 1;
const MAX_TEXT_POSITIONS: usize = 602;
const MAX_MEL_POSITIONS: usize = 1818;
const MAX_TRANSFORMER_POSITIONS: usize = 2420;

/// Prepared conditioning and text embeddings `[1, prefix_T, 1280]`, excluding start-mel.
pub(super) struct PreparedInputs {
    /// Conditioning/text embeddings `[1, prefix_T, 1280]`, without start-mel.
    pub(super) embeddings: Tensor,
    /// Fake ids `[1, prefix_T+1]`, including start-mel 8192.
    pub(super) fake_input_ids: Vec<u32>,
    /// Attention validity mask `[1, prefix_T+1]`, including left-pad zeros.
    pub(super) attention_mask: Vec<u8>,
    /// Prefix length excluding the final start-mel row.
    pub(super) prefix_len: usize,
}

/// GPT-2 decoder with 24 layers, hidden width 1280, and mel vocabulary size 8194.
pub(super) struct GptDecoder {
    text_embedding: Embedding,
    mel_embedding: Embedding,
    text_position: Embedding,
    mel_position: Embedding,
    speed_embedding: Embedding,
    layers: Vec<GptBlock>,
    transformer_norm: LayerNorm,
    final_norm: LayerNorm,
    mel_head: Linear,
    compute_dtype: DType,
}

impl GptDecoder {
    /// Loads GPT-2 weights in F16 for CUDA or F32 for CPU generation.
    pub(super) fn load(vb: VarBuilder<'_>, compute_dtype: DType) -> Result<Self> {
        let mut layers = Vec::with_capacity(LAYERS);
        for index in 0..LAYERS {
            layers.push(GptBlock::load(index, vb.pp("gpt"))?);
        }
        Ok(Self {
            text_embedding: candle_nn::embedding(12001, WIDTH, vb.pp("text_embedding"))?,
            mel_embedding: candle_nn::embedding(MEL_HEAD_SIZE, WIDTH, vb.pp("mel_embedding"))?,
            text_position: candle_nn::embedding(
                MAX_TEXT_POSITIONS,
                WIDTH,
                vb.pp("text_pos_embedding.emb"),
            )?,
            mel_position: candle_nn::embedding(
                MAX_MEL_POSITIONS,
                WIDTH,
                vb.pp("mel_pos_embedding.emb"),
            )?,
            speed_embedding: candle_nn::embedding(2, WIDTH, vb.pp("speed_emb"))?,
            layers,
            transformer_norm: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("gpt.ln_f"))?,
            final_norm: candle_nn::layer_norm(WIDTH, 1e-5, vb.pp("final_norm"))?,
            mel_head: candle_nn::linear(WIDTH, MEL_HEAD_SIZE, vb.pp("mel_head"))?,
            compute_dtype,
        })
    }

    /// Builds `[1, prefix_T, 1280]` conditioning/text embeddings and fake ids plus start-mel.
    pub(super) fn prepare_inputs(
        &self,
        speaker_latents: &Tensor,
        emovec: &Tensor,
        text_ids: &[u32],
    ) -> Result<PreparedInputs> {
        let (batch, latent_count, width) = speaker_latents.dims3()?;
        if batch != 1 || latent_count != 32 || width != WIDTH {
            candle_core::bail!(
                "IndexTTS speaker latents must be [1,32,{WIDTH}], got [B,{latent_count},{width}]"
            );
        }
        if emovec.dims() != [1, WIDTH] {
            candle_core::bail!("IndexTTS emotion vector must be [1,{WIDTH}]");
        }
        let emotion = emovec.reshape((1, 1, WIDTH))?;
        let speaker = speaker_latents
            .broadcast_add(&emotion)?
            .to_dtype(self.compute_dtype)?;
        let speed_half = self
            .speed_embedding
            .forward(&token_tensor(
                self.speed_embedding.embeddings().device(),
                &[1],
                (1,),
            )?)?
            .unsqueeze(1)?;
        let speed_normal = self
            .speed_embedding
            .forward(&token_tensor(
                self.speed_embedding.embeddings().device(),
                &[0],
                (1,),
            )?)?
            .unsqueeze(1)?;

        let mut filtered_text = Vec::with_capacity(text_ids.len() + 2);
        filtered_text.push(TEXT_START);
        filtered_text.extend(
            text_ids
                .iter()
                .copied()
                .filter(|&token| token != TEXT_START && token != TEXT_STOP),
        );
        filtered_text.push(TEXT_STOP);
        if filtered_text.len() > MAX_TEXT_POSITIONS {
            candle_core::bail!(
                "IndexTTS text sequence has {} positions; limit is {MAX_TEXT_POSITIONS}",
                filtered_text.len()
            );
        }
        let padding = text_ids.len() + 2 - filtered_text.len();
        let target_text_len = text_ids.len() + 2;
        if target_text_len > MAX_TEXT_POSITIONS {
            candle_core::bail!(
                "IndexTTS padded text sequence has {target_text_len} positions; limit is {MAX_TEXT_POSITIONS}"
            );
        }
        let device = self.text_embedding.embeddings().device();
        let text_ids_tensor = token_tensor(device, &filtered_text, (filtered_text.len(),))?
            .reshape((1, filtered_text.len()))?;
        let positions: Vec<u32> = (0..filtered_text.len())
            .map(|position| position as u32)
            .collect();
        let position_tensor = token_tensor(device, &positions, (1, positions.len()))?;
        let text = self
            .text_embedding
            .forward(&text_ids_tensor)?
            .broadcast_add(&self.text_position.forward(&position_tensor)?)?;
        let condition_and_text = Tensor::cat(&[&speaker, &speed_half, &speed_normal, &text], 1)?;
        let embeddings = if padding == 0 {
            condition_and_text
        } else {
            let zero_pad = Tensor::zeros((1, padding, WIDTH), self.compute_dtype, device)?;
            Tensor::cat(&[&zero_pad, &condition_and_text], 1)?
        };
        let prefix_len = embeddings.dim(1)?;
        let mut fake_input_ids = vec![1; prefix_len];
        fake_input_ids.push(MEL_START);
        let mut attention_mask = vec![0_u8; padding];
        attention_mask.resize(prefix_len, 1);
        attention_mask.push(1);
        Ok(PreparedInputs {
            embeddings,
            fake_input_ids,
            attention_mask,
            prefix_len,
        })
    }

    /// Prefills conditioning plus start-mel, returning raw logits `[1, 8194]` and one-layer K/V.
    pub(super) fn prefill(&self, prepared: &PreparedInputs) -> Result<(Tensor, DecoderCache)> {
        let start = self.embed_mel(&[MEL_START], &[0], (1, 1))?;
        let mut hidden = Tensor::cat(&[&prepared.embeddings, &start], 1)?;
        let sequence = hidden.dim(1)?;
        self.check_transformer_length(sequence)?;
        let mask = self.causal_mask(sequence, Some(&prepared.attention_mask))?;
        let mut caches: Vec<LayerKvCache> = Vec::with_capacity(self.layers.len());
        for layer in &self.layers {
            let (next, cache) = layer.forward_prefill(&hidden, &mask)?;
            hidden = next;
            caches.push(cache);
        }
        let last = hidden.narrow(1, sequence - 1, 1)?;
        let logits = self
            .mel_head
            .forward(
                &self
                    .final_norm
                    .forward(&self.transformer_norm.forward(&last)?)?,
            )?
            .squeeze(1)?;
        Ok((logits, DecoderCache { layers: caches }))
    }

    /// Decodes one `[beams, 1]` token batch at its official mel position into `[beams, 8194]` logits.
    pub(super) fn decode_token(
        &self,
        token_ids: &[u32],
        mel_position: usize,
        cache: &mut DecoderCache,
        attention_mask: &[u8],
    ) -> Result<Tensor> {
        if cache.layers.is_empty()
            || token_ids.is_empty()
            || token_ids.len() != cache.layers[0].key.dim(0)?
        {
            candle_core::bail!("IndexTTS GPT token and cache beam counts do not match");
        }
        if attention_mask.len() != cache.layers[0].key.dim(2)? + 1 {
            candle_core::bail!("IndexTTS GPT attention mask does not match the K/V cache length");
        }
        let mut hidden = self.embed_mel(
            token_ids,
            &vec![mel_position; token_ids.len()],
            (token_ids.len(), 1),
        )?;
        let mask = self.key_padding_mask(attention_mask)?;
        for (layer, layer_cache) in self.layers.iter().zip(&mut cache.layers) {
            let (next, next_cache) = layer.forward_step(&hidden, layer_cache, &mask)?;
            hidden = next;
            *layer_cache = next_cache;
        }
        let normalized = self
            .final_norm
            .forward(&self.transformer_norm.forward(&hidden)?)?;
        self.mel_head.forward(&normalized)?.squeeze(1)
    }

    /// Runs the non-sampling GPT pass and returns final-normed latent rows `[1, N, 1280]`.
    pub(super) fn latent_pass(
        &self,
        speaker_latents: &Tensor,
        emovec: &Tensor,
        text_ids: &[u32],
        codes_without_stop: &[u32],
    ) -> Result<Tensor> {
        if codes_without_stop.contains(&MEL_STOP) {
            candle_core::bail!("IndexTTS latent pass expects codes without stop token 8193");
        }
        let prepared = self.prepare_inputs(speaker_latents, emovec, text_ids)?;
        let mut mel_ids = Vec::with_capacity(codes_without_stop.len() + 2);
        mel_ids.push(MEL_START);
        mel_ids.extend_from_slice(codes_without_stop);
        mel_ids.push(MEL_STOP);
        let positions: Vec<usize> = (0..mel_ids.len()).collect();
        let mel = self.embed_mel(&mel_ids, &positions, (1, mel_ids.len()))?;
        let full_input = Tensor::cat(&[&prepared.embeddings, &mel], 1)?;
        let hidden = self.forward_full(&full_input, None)?;
        hidden.narrow(1, prepared.prefix_len, codes_without_stop.len())
    }

    fn embed_mel(
        &self,
        token_ids: &[u32],
        positions: &[usize],
        shape: (usize, usize),
    ) -> Result<Tensor> {
        if token_ids.len() != positions.len()
            || token_ids.is_empty()
            || shape.0.checked_mul(shape.1) != Some(token_ids.len())
        {
            candle_core::bail!("IndexTTS mel token and position counts must be equal and nonzero");
        }
        if positions
            .iter()
            .any(|&position| position >= MAX_MEL_POSITIONS)
        {
            candle_core::bail!("IndexTTS mel position exceeds {MAX_MEL_POSITIONS}");
        }
        let (ids, position_tensor) = mel_token_tensors(
            self.mel_position.embeddings().device(),
            token_ids,
            positions,
            shape,
        )?;
        self.mel_embedding
            .forward(&ids)?
            .broadcast_add(&self.mel_position.forward(&position_tensor)?)
    }

    fn forward_full(&self, input: &Tensor, attention_mask: Option<&[u8]>) -> Result<Tensor> {
        let sequence = input.dim(1)?;
        self.check_transformer_length(sequence)?;
        let mask = self.causal_mask(sequence, attention_mask)?;
        let mut hidden = input.clone();
        for layer in &self.layers {
            hidden = layer.forward_full(&hidden, &mask)?;
        }
        self.final_norm
            .forward(&self.transformer_norm.forward(&hidden)?)
    }

    fn causal_mask(&self, sequence: usize, attention_mask: Option<&[u8]>) -> Result<Tensor> {
        if let Some(mask) = attention_mask
            && mask.len() != sequence
        {
            candle_core::bail!("IndexTTS GPT causal mask length does not match its sequence");
        }
        let masked_value = match self.compute_dtype {
            DType::F16 => -65_504.0_f32,
            _ => f32::MIN,
        };
        let mut values = vec![0.0_f32; sequence * sequence];
        for query in 0..sequence {
            for key in 0..sequence {
                if key > query || attention_mask.is_some_and(|mask| mask[key] == 0) {
                    values[query * sequence + key] = masked_value;
                }
            }
        }
        Tensor::from_vec(
            values,
            (1, 1, sequence, sequence),
            self.mel_embedding.embeddings().device(),
        )?
        .to_dtype(self.compute_dtype)
    }

    fn key_padding_mask(&self, attention_mask: &[u8]) -> Result<Tensor> {
        let masked_value = match self.compute_dtype {
            DType::F16 => -65_504.0_f32,
            _ => f32::MIN,
        };
        let values: Vec<f32> = attention_mask
            .iter()
            .map(|&valid| if valid == 0 { masked_value } else { 0.0 })
            .collect();
        Tensor::from_vec(
            values,
            (1, 1, 1, attention_mask.len()),
            self.mel_embedding.embeddings().device(),
        )?
        .to_dtype(self.compute_dtype)
    }

    fn check_transformer_length(&self, sequence: usize) -> Result<()> {
        if sequence > MAX_TRANSFORMER_POSITIONS {
            candle_core::bail!(
                "IndexTTS GPT sequence has {sequence} positions; limit is {MAX_TRANSFORMER_POSITIONS}"
            );
        }
        Ok(())
    }
}

fn token_tensor(
    device: &Device,
    values: &[u32],
    shape: impl Into<candle_core::Shape>,
) -> Result<Tensor> {
    Tensor::from_vec(values.to_vec(), shape, device)
}

fn mel_token_tensors(
    device: &Device,
    token_ids: &[u32],
    positions: &[usize],
    shape: (usize, usize),
) -> Result<(Tensor, Tensor)> {
    if token_ids.is_empty()
        || token_ids.len() != positions.len()
        || shape.0.checked_mul(shape.1) != Some(token_ids.len())
    {
        candle_core::bail!("IndexTTS mel token and position counts must match and be nonzero");
    }
    let ids = token_tensor(device, token_ids, shape)?;
    let position_ids: Vec<u32> = positions.iter().map(|&value| value as u32).collect();
    let position_tensor = token_tensor(device, &position_ids, shape)?;
    Ok((ids, position_tensor))
}

#[cfg(test)]
mod tests {
    use candle_core::Device;

    use super::mel_token_tensors;

    #[test]
    fn mel_tokens_keep_beams_in_the_batch_axis() {
        let (ids, positions) =
            mel_token_tensors(&Device::Cpu, &[10, 20, 30], &[2, 2, 2], (3, 1)).unwrap();
        assert_eq!(ids.dims(), [3, 1]);
        assert_eq!(positions.dims(), [3, 1]);
        assert_eq!(ids.to_vec2::<u32>().unwrap(), [[10], [20], [30]]);
    }
}
