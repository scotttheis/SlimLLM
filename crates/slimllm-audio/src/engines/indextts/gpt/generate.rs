//! UnifiedVoice token generation options and the cached single-beam decoding loop.

use candle_core::{DType, Result, Tensor};
use rand::SeedableRng;
use rand::rngs::StdRng;

use super::super::stop_if_cancelled;
use super::beam::generate_beams;
use super::decoder::{GptDecoder, PreparedInputs};
use super::sampling::{
    apply_repetition_penalty, apply_sampling_warpers, sample_without_replacement,
};
use crate::traits::Cancel;

const DEFAULT_EOS_TOKEN: u32 = 8193;

/// Hugging Face generation settings, including official IndexTTS defaults for `[1, T]` codes.
#[derive(Clone, Debug)]
pub(in crate::engines::indextts) struct SamplingOptions {
    /// Enables multinomial sampling for the configured beam count.
    pub(in crate::engines::indextts) do_sample: bool,
    /// Number of live hypotheses; three is the official IndexTTS beam count.
    pub(in crate::engines::indextts) num_beams: usize,
    /// Nucleus sampling threshold applied after temperature and top-k filtering.
    pub(in crate::engines::indextts) top_p: f32,
    /// Number of highest-scoring tokens retained before nucleus filtering.
    pub(in crate::engines::indextts) top_k: usize,
    /// Sampling temperature applied to log-probabilities.
    pub(in crate::engines::indextts) temperature: f32,
    /// Repetition penalty applied to generated history and fake prompt ids.
    pub(in crate::engines::indextts) repetition_penalty: f32,
    /// Exponent used to rank completed beam hypotheses.
    pub(in crate::engines::indextts) length_penalty: f32,
    /// Maximum generated mel tokens, including stop token 8193 when emitted.
    pub(in crate::engines::indextts) max_mel_tokens: usize,
    /// Stop token for generated mel codes; official IndexTTS uses 8193.
    pub(in crate::engines::indextts) eos_token_id: u32,
    /// Optional deterministic seed, passed from `SpeakRequest.seed`.
    pub(in crate::engines::indextts) seed: Option<u64>,
}

impl Default for SamplingOptions {
    fn default() -> Self {
        Self {
            do_sample: true,
            num_beams: 3,
            top_p: 0.8,
            top_k: 30,
            temperature: 0.8,
            repetition_penalty: 10.0,
            length_penalty: 0.0,
            max_mel_tokens: 1500,
            eos_token_id: DEFAULT_EOS_TOKEN,
            seed: None,
        }
    }
}

impl SamplingOptions {
    fn validate(&self) -> Result<()> {
        if self.num_beams == 0 {
            candle_core::bail!("IndexTTS generation needs at least one beam");
        }
        if self.max_mel_tokens == 0 {
            candle_core::bail!("IndexTTS max_mel_tokens must allow at least one output token");
        }
        if !self.top_p.is_finite() || self.top_p <= 0.0 || self.top_p > 1.0 {
            candle_core::bail!("IndexTTS top_p must be in (0, 1]");
        }
        if !self.temperature.is_finite() || self.temperature <= 0.0 {
            candle_core::bail!("IndexTTS temperature must be positive and finite");
        }
        if !self.repetition_penalty.is_finite() || self.repetition_penalty <= 0.0 {
            candle_core::bail!("IndexTTS repetition_penalty must be positive and finite");
        }
        if !self.length_penalty.is_finite() {
            candle_core::bail!("IndexTTS length_penalty must be finite");
        }
        Ok(())
    }
}

/// One step's five highest raw GPT logits with their vocabulary ids.
#[derive(Clone, Debug)]
pub(in crate::engines::indextts) struct TopFive {
    /// Raw model values `[5]`, before repetition or sampling processors.
    pub(in crate::engines::indextts) values: [f32; 5],
    /// Vocabulary ids `[5]` in descending raw-logit order.
    pub(in crate::engines::indextts) ids: [u32; 5],
}

/// Generated mel codes `[1, T]` and raw top-five diagnostics `[T, 5]`.
#[derive(Clone, Debug)]
pub(in crate::engines::indextts) struct GenerationOutput {
    /// Output mel token ids `[1, T]`, including stop token 8193 when emitted.
    pub(in crate::engines::indextts) codes: Vec<u32>,
    /// Raw logits' top-five values and ids for every generated step.
    pub(in crate::engines::indextts) logits_top5: Vec<TopFive>,
}

/// Runs cached GPT decoding with greedy, sampling, or beam search options; `cancel` is checked
/// before every token.
pub(super) fn generate(
    decoder: &GptDecoder,
    prepared: &PreparedInputs,
    options: &SamplingOptions,
    cancel: &Cancel,
) -> Result<GenerationOutput> {
    options.validate()?;
    let seed = match options.seed {
        Some(seed) => seed,
        None => rand::random(),
    };
    let mut rng = StdRng::seed_from_u64(seed);
    let (logits, cache) = decoder.prefill(prepared)?;
    if options.num_beams > 1 {
        generate_beams(decoder, prepared, options, cancel, logits, cache, &mut rng)
    } else {
        generate_single(decoder, prepared, options, cancel, logits, cache, &mut rng)
    }
}

fn generate_single(
    decoder: &GptDecoder,
    prepared: &PreparedInputs,
    options: &SamplingOptions,
    cancel: &Cancel,
    mut logits: Tensor,
    mut cache: super::decoder_layers::DecoderCache,
    rng: &mut StdRng,
) -> Result<GenerationOutput> {
    let max_new_tokens = options.max_mel_tokens;
    let mut codes = Vec::with_capacity(max_new_tokens);
    let mut history = prepared.fake_input_ids.clone();
    let mut attention_mask = prepared.attention_mask.clone();
    let mut logits_top5 = Vec::with_capacity(max_new_tokens);

    for step in 0..max_new_tokens {
        stop_if_cancelled(cancel)?;
        let rows = logits_to_rows(&logits)?;
        let raw = rows
            .first()
            .ok_or_else(|| candle_core::Error::Msg("IndexTTS GPT returned no logits".to_owned()))?;
        logits_top5.push(top_five(raw)?);
        let mut scores = raw.clone();
        apply_repetition_penalty(&mut scores, &history, options.repetition_penalty)?;
        if options.do_sample {
            apply_sampling_warpers(
                &mut scores,
                options.temperature,
                options.top_k,
                options.top_p,
                1,
            )?;
        }
        let token = if options.do_sample {
            sample_without_replacement(&scores, 1, rng)?
                .first()
                .copied()
                .ok_or_else(|| {
                    candle_core::Error::Msg("IndexTTS sampling returned no token".to_owned())
                })? as u32
        } else {
            argmax(&scores)? as u32
        };
        codes.push(token);
        history.push(token);
        if token == options.eos_token_id || step + 1 == max_new_tokens {
            break;
        }

        attention_mask.push(1);
        let mel_position = attention_mask
            .len()
            .checked_sub(prepared.prefix_len)
            .ok_or_else(|| {
                candle_core::Error::Msg("IndexTTS GPT mel position underflow".to_owned())
            })?;
        logits = decoder.decode_token(&[token], mel_position, &mut cache, &attention_mask)?;
    }

    Ok(GenerationOutput { codes, logits_top5 })
}

/// Copies raw GPT logits `[beams, vocabulary]` to F32 CPU rows for sampling.
pub(super) fn logits_to_rows(logits: &Tensor) -> Result<Vec<Vec<f32>>> {
    logits
        .to_device(&candle_core::Device::Cpu)?
        .to_dtype(DType::F32)?
        .to_vec2::<f32>()
}

/// Selects the five largest raw logits `[V]` and their token ids `[5]`.
pub(super) fn top_five(scores: &[f32]) -> Result<TopFive> {
    if scores.len() < 5 {
        candle_core::bail!("IndexTTS GPT needs at least five vocabulary logits");
    }
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|&left, &right| {
        scores[right]
            .total_cmp(&scores[left])
            .then_with(|| left.cmp(&right))
    });
    let mut values = [0.0; 5];
    let mut ids = [0_u32; 5];
    for (index, &token) in order.iter().take(5).enumerate() {
        values[index] = scores[token];
        ids[index] = u32::try_from(token).map_err(|_| {
            candle_core::Error::Msg("IndexTTS vocabulary id exceeds u32".to_owned())
        })?;
    }
    Ok(TopFive { values, ids })
}

fn argmax(scores: &[f32]) -> Result<usize> {
    let Some((&first, rest)) = scores.split_first() else {
        candle_core::bail!("IndexTTS GPT returned an empty vocabulary row");
    };
    let mut best = 0;
    let mut best_score = first;
    for (index, &score) in rest.iter().enumerate() {
        if score > best_score {
            best = index + 1;
            best_score = score;
        }
    }
    if best_score.is_nan() {
        candle_core::bail!("IndexTTS GPT returned NaN logits");
    }
    Ok(best)
}
