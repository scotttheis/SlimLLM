//! Hugging Face beam-search bookkeeping and beam-sampling loop for UnifiedVoice.

use candle_core::{Result, Tensor};
use rand::rngs::StdRng;

use super::super::stop_if_cancelled;
use super::decoder::{GptDecoder, PreparedInputs};
use super::decoder_layers::DecoderCache;
use super::generate::{GenerationOutput, SamplingOptions, logits_to_rows};
use super::sampling::{
    apply_repetition_penalty, apply_sampling_warpers, log_softmax, sample_without_replacement,
};
use crate::traits::Cancel;

#[derive(Clone)]
struct BeamState {
    history: Vec<u32>,
    codes: Vec<u32>,
    score: f32,
}

/// A scored token candidate from a parent beam, with token ids in `[0, 8194)`.
#[derive(Clone, Copy, Debug)]
pub(super) struct BeamCandidate {
    /// Cumulative log probability before length normalization.
    pub(super) score: f32,
    /// Next vocabulary id `[1]`.
    pub(super) token_id: u32,
    /// Parent beam index `[1]` in the current cache batch.
    pub(super) parent: usize,
}

struct BeamSelection {
    active: Vec<BeamCandidate>,
    finished: Vec<BeamCandidate>,
}

/// Runs beam search or sampling with a key/value cache `[beams, 20, cached_T, 64]`.
pub(super) fn generate_beams(
    decoder: &GptDecoder,
    prepared: &PreparedInputs,
    options: &SamplingOptions,
    cancel: &Cancel,
    mut logits: Tensor,
    cache: DecoderCache,
    rng: &mut StdRng,
) -> Result<GenerationOutput> {
    let max_new_tokens = options.max_mel_tokens;
    let beam_count = options.num_beams;
    let vocabulary = logits.dim(1)?;
    logits = logits
        .broadcast_as((beam_count, vocabulary))?
        .contiguous()?;
    let mut cache = cache.repeat_beams(beam_count)?;
    let mut beams: Vec<BeamState> = (0..beam_count)
        .map(|index| BeamState {
            history: prepared.fake_input_ids.clone(),
            codes: Vec::with_capacity(max_new_tokens),
            score: if index == 0 { 0.0 } else { -1.0e9 },
        })
        .collect();
    let mut finished = Vec::<(Vec<u32>, f32)>::with_capacity(beam_count);
    let mut attention_mask = prepared.attention_mask.clone();
    let mut logits_top5 = Vec::with_capacity(max_new_tokens);

    for step in 0..max_new_tokens {
        stop_if_cancelled(cancel)?;
        let rows = logits_to_rows(&logits)?;
        if rows.len() != beam_count {
            candle_core::bail!(
                "IndexTTS GPT returned {} beam logits; expected {beam_count}",
                rows.len()
            );
        }
        logits_top5.push(super::generate::top_five(&rows[0])?);
        let candidates = build_candidates(&rows, &beams, options, rng)?;
        let best_step_score = candidates
            .iter()
            .map(|candidate| candidate.score)
            .fold(f32::NEG_INFINITY, f32::max);
        let selection = select_beam_candidates(&candidates, beam_count, options.eos_token_id)?;
        let generated_len = step + 1;

        for candidate in &selection.finished {
            let mut codes = beams[candidate.parent].codes.clone();
            codes.push(candidate.token_id);
            let score = normalized_score(candidate.score, generated_len, options.length_penalty);
            finished.push((codes, score));
        }
        finished.sort_by(|left, right| right.1.total_cmp(&left.1));
        finished.truncate(beam_count);

        let parents: Vec<usize> = selection
            .active
            .iter()
            .map(|candidate| candidate.parent)
            .collect();
        let mut next_beams = Vec::with_capacity(selection.active.len());
        let mut next_tokens = Vec::with_capacity(selection.active.len());
        for candidate in selection.active {
            let mut state = beams[candidate.parent].clone();
            state.history.push(candidate.token_id);
            state.codes.push(candidate.token_id);
            state.score = candidate.score;
            next_tokens.push(candidate.token_id);
            next_beams.push(state);
        }
        if next_beams.is_empty() {
            break;
        }
        cache.reorder(&parents)?;
        beams = next_beams;

        let is_done = finished.len() == beam_count
            && finished.last().is_some_and(|worst| {
                worst.1 >= normalized_score(best_step_score, generated_len, options.length_penalty)
            });
        if is_done || generated_len == max_new_tokens {
            break;
        }

        attention_mask.push(1);
        let mel_position = attention_mask
            .len()
            .checked_sub(prepared.prefix_len)
            .ok_or_else(|| {
                candle_core::Error::Msg("IndexTTS GPT mel position underflow".to_owned())
            })?;
        logits = decoder.decode_token(&next_tokens, mel_position, &mut cache, &attention_mask)?;
    }

    for beam in beams {
        let score = normalized_score(beam.score, beam.codes.len(), options.length_penalty);
        finished.push((beam.codes, score));
    }
    finished.sort_by(|left, right| right.1.total_cmp(&left.1));
    let Some((codes, _)) = finished.into_iter().next() else {
        candle_core::bail!("IndexTTS beam search produced no complete or active sequence");
    };
    Ok(GenerationOutput { codes, logits_top5 })
}

fn build_candidates(
    logits: &[Vec<f32>],
    beams: &[BeamState],
    options: &SamplingOptions,
    rng: &mut StdRng,
) -> Result<Vec<BeamCandidate>> {
    let vocabulary = logits
        .first()
        .ok_or_else(|| candle_core::Error::Msg("IndexTTS GPT returned no beam rows".to_owned()))?
        .len();
    let mut all_scores = Vec::with_capacity(logits.len() * vocabulary);
    for (beam, raw) in beams.iter().zip(logits) {
        if raw.len() != vocabulary {
            candle_core::bail!("IndexTTS GPT beam logits have different vocabulary sizes");
        }
        let mut scores = log_softmax(raw)?;
        apply_repetition_penalty(&mut scores, &beam.history, options.repetition_penalty)?;
        if options.do_sample {
            apply_sampling_warpers(
                &mut scores,
                options.temperature,
                options.top_k,
                options.top_p,
                2,
            )?;
        }
        all_scores.extend(scores.into_iter().map(|score| score + beam.score));
    }
    let candidate_count = 2 * options.num_beams;
    let selected = if options.do_sample {
        sample_without_replacement(&all_scores, candidate_count, rng)?
    } else {
        let mut order: Vec<usize> = (0..all_scores.len()).collect();
        order.sort_by(|&left, &right| {
            all_scores[right]
                .total_cmp(&all_scores[left])
                .then_with(|| left.cmp(&right))
        });
        order.into_iter().take(candidate_count).collect()
    };
    selected
        .into_iter()
        .map(|index| {
            let parent = index / vocabulary;
            let token_id = u32::try_from(index % vocabulary).map_err(|_| {
                candle_core::Error::Msg("IndexTTS vocabulary id exceeds u32".to_owned())
            })?;
            Ok(BeamCandidate {
                score: all_scores[index],
                token_id,
                parent,
            })
        })
        .collect()
}

fn select_beam_candidates(
    candidates: &[BeamCandidate],
    beam_count: usize,
    eos_token_id: u32,
) -> Result<BeamSelection> {
    if beam_count == 0 || candidates.is_empty() {
        candle_core::bail!("IndexTTS beam selection needs candidates and at least one beam");
    }
    let mut ordered = candidates.to_vec();
    ordered.sort_by(|left, right| right.score.total_cmp(&left.score));
    let mut active = Vec::with_capacity(beam_count);
    let mut finished = Vec::new();
    for (rank, candidate) in ordered.into_iter().enumerate() {
        if candidate.token_id == eos_token_id {
            if rank < beam_count {
                finished.push(candidate);
            }
        } else if active.len() < beam_count {
            active.push(candidate);
        }
        if active.len() == beam_count {
            break;
        }
    }
    if active.len() != beam_count {
        candle_core::bail!(
            "IndexTTS beam candidate set yielded {} live beams; expected {beam_count}",
            active.len()
        );
    }
    Ok(BeamSelection { active, finished })
}

fn normalized_score(score: f32, generated_len: usize, length_penalty: f32) -> f32 {
    if generated_len == 0 {
        score
    } else {
        score / (generated_len as f32).powf(length_penalty)
    }
}

#[cfg(test)]
mod tests {
    use super::super::sampling::log_softmax;
    use super::{BeamCandidate, select_beam_candidates};

    #[test]
    fn beam_selection_tracks_parents_and_top_ranked_eos_from_tiny_logits() {
        let logits = [[4.0_f32, 3.0, 2.0, 1.0], [0.5, 0.4, 0.3, 2.0]];
        let beam_scores = [0.0_f32, -0.1];
        let candidates: Vec<BeamCandidate> = logits
            .iter()
            .enumerate()
            .flat_map(|(parent, row)| {
                let log_probs = log_softmax(row).unwrap();
                log_probs
                    .into_iter()
                    .enumerate()
                    .map(move |(token, score)| BeamCandidate {
                        score: score + beam_scores[parent],
                        token_id: token as u32,
                        parent,
                    })
            })
            .collect();
        let selected = select_beam_candidates(&candidates, 2, 3).unwrap();
        assert_eq!(selected.active.len(), 2);
        assert_eq!(selected.active[0].token_id, 0);
        assert_eq!(selected.active[0].parent, 0);
        assert_eq!(selected.active[1].token_id, 1);
        assert_eq!(selected.active[1].parent, 0);
        assert_eq!(selected.finished.len(), 1);
        assert_eq!(selected.finished[0].token_id, 3);
        assert_eq!(selected.finished[0].parent, 1);
    }
}
