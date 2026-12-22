//! Logit processors and categorical sampling used by UnifiedVoice generation.

use candle_core::Result;
use rand::RngExt;
use rand::rngs::StdRng;

/// Applies Hugging Face repetition penalty to previously seen ids in logits `[V]`.
pub(super) fn apply_repetition_penalty(
    scores: &mut [f32],
    history: &[u32],
    penalty: f32,
) -> Result<()> {
    if !penalty.is_finite() || penalty <= 0.0 {
        candle_core::bail!("IndexTTS repetition penalty must be positive and finite");
    }
    let mut seen = vec![false; scores.len()];
    for &token in history {
        let index = token as usize;
        let Some(score) = scores.get_mut(index) else {
            candle_core::bail!("IndexTTS history token {token} is outside the vocabulary");
        };
        if !seen[index] {
            *score = if *score < 0.0 {
                *score * penalty
            } else {
                *score / penalty
            };
            seen[index] = true;
        }
    }
    Ok(())
}

/// Applies temperature, top-k and top-p in their official order to logits `[V]`.
pub(super) fn apply_sampling_warpers(
    scores: &mut [f32],
    temperature: f32,
    top_k: usize,
    top_p: f32,
    min_tokens_to_keep: usize,
) -> Result<()> {
    if !temperature.is_finite() || temperature <= 0.0 {
        candle_core::bail!("IndexTTS temperature must be positive and finite");
    }
    for score in scores.iter_mut() {
        *score /= temperature;
    }
    top_k_filter(scores, top_k, min_tokens_to_keep)?;
    top_p_filter(scores, top_p, min_tokens_to_keep)
}

/// Removes logits below the top-k threshold while preserving ties in `[V]`.
pub(super) fn top_k_filter(
    scores: &mut [f32],
    top_k: usize,
    min_tokens_to_keep: usize,
) -> Result<()> {
    if scores.is_empty() {
        candle_core::bail!("IndexTTS top-k cannot filter an empty vocabulary");
    }
    if top_k == 0 {
        return Ok(());
    }
    let keep = top_k.max(min_tokens_to_keep.max(1)).min(scores.len());
    let mut ordered = scores.to_vec();
    ordered.sort_by(|left, right| right.total_cmp(left));
    let threshold = ordered[keep - 1];
    for score in scores {
        if *score < threshold {
            *score = f32::NEG_INFINITY;
        }
    }
    Ok(())
}

/// Keeps the probability prefix for nucleus sampling over logits `[V]`.
pub(super) fn top_p_filter(
    scores: &mut [f32],
    top_p: f32,
    min_tokens_to_keep: usize,
) -> Result<()> {
    if scores.is_empty() {
        candle_core::bail!("IndexTTS top-p cannot filter an empty vocabulary");
    }
    if !top_p.is_finite() || top_p <= 0.0 || top_p > 1.0 {
        candle_core::bail!("IndexTTS top_p must be in (0, 1]");
    }
    if top_p == 1.0 {
        return Ok(());
    }
    let mut order: Vec<usize> = (0..scores.len()).collect();
    order.sort_by(|&left, &right| scores[right].total_cmp(&scores[left]));
    let maximum = scores[order[0]];
    if !maximum.is_finite() {
        candle_core::bail!("IndexTTS top-p requires at least one finite logit");
    }
    let normalizer: f64 = order
        .iter()
        .map(|&index| f64::from((scores[index] - maximum).exp()))
        .sum();
    if !normalizer.is_finite() || normalizer <= 0.0 {
        candle_core::bail!("IndexTTS top-p probability normalizer is invalid");
    }
    let mut cumulative = 0.0_f64;
    let mut keep = min_tokens_to_keep.max(1).min(scores.len());
    for (rank, &index) in order.iter().enumerate() {
        cumulative += f64::from((scores[index] - maximum).exp()) / normalizer;
        keep = keep.max(rank + 1);
        if cumulative > f64::from(top_p) {
            break;
        }
    }
    for &index in order.iter().skip(keep) {
        scores[index] = f32::NEG_INFINITY;
    }
    Ok(())
}

/// Returns normalized log probabilities from logits `[V]` using F32 arithmetic.
pub(super) fn log_softmax(scores: &[f32]) -> Result<Vec<f32>> {
    if scores.is_empty() {
        candle_core::bail!("IndexTTS log-softmax cannot process an empty vocabulary");
    }
    if scores
        .iter()
        .any(|score| score.is_nan() || *score == f32::INFINITY)
    {
        candle_core::bail!("IndexTTS GPT logits contain NaN or positive infinity");
    }
    let maximum = scores.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    if !maximum.is_finite() {
        candle_core::bail!("IndexTTS GPT logits contain no finite value");
    }
    let total: f32 = scores.iter().map(|score| (*score - maximum).exp()).sum();
    let log_normalizer = maximum + total.ln();
    Ok(scores.iter().map(|score| *score - log_normalizer).collect())
}

/// Samples distinct flattened beam-token indices from scores `[beams * V]`.
pub(super) fn sample_without_replacement(
    scores: &[f32],
    count: usize,
    rng: &mut StdRng,
) -> Result<Vec<usize>> {
    if count == 0 || scores.is_empty() || count > scores.len() {
        candle_core::bail!("IndexTTS multinomial sample count is outside its score row");
    }
    let maximum = scores
        .iter()
        .copied()
        .filter(|score| score.is_finite())
        .fold(f32::NEG_INFINITY, f32::max);
    if !maximum.is_finite() {
        candle_core::bail!("IndexTTS cannot sample from a distribution without finite scores");
    }
    let mut weights: Vec<f64> = scores
        .iter()
        .map(|&score| {
            if score.is_finite() {
                f64::from((score - maximum).exp())
            } else {
                0.0
            }
        })
        .collect();
    let mut selected = Vec::with_capacity(count);
    for _ in 0..count {
        let total: f64 = weights.iter().sum();
        let index = if total.is_finite() && total > 0.0 {
            let target = rng.random::<f64>() * total;
            let mut cumulative = 0.0_f64;
            let mut chosen = None;
            for (index, &weight) in weights.iter().enumerate() {
                cumulative += weight;
                if target < cumulative {
                    chosen = Some(index);
                    break;
                }
            }
            chosen.or_else(|| weights.iter().rposition(|&weight| weight > 0.0))
        } else {
            let zeros: Vec<usize> = weights
                .iter()
                .enumerate()
                .filter_map(|(index, &weight)| (weight == 0.0).then_some(index))
                .collect();
            if zeros.is_empty() {
                candle_core::bail!("IndexTTS multinomial distribution has no remaining mass");
            }
            Some(zeros[rng.random_range(0..zeros.len())])
        };
        let Some(index) = index else {
            candle_core::bail!("IndexTTS multinomial could not choose a token");
        };
        weights[index] = 0.0;
        selected.push(index);
    }
    Ok(selected)
}

#[cfg(test)]
mod tests {
    use super::{apply_repetition_penalty, top_k_filter, top_p_filter};

    #[test]
    fn repetition_penalty_scales_each_seen_token_once_by_sign() {
        let mut scores = vec![2.0_f32, -3.0, 4.0];
        apply_repetition_penalty(&mut scores, &[1, 0, 1], 2.0).unwrap();
        assert_eq!(scores, [1.0, -6.0, 4.0]);
    }

    #[test]
    fn top_k_filter_keeps_the_highest_logits() {
        let mut scores = vec![1.0_f32, 4.0, 3.0, 2.0];
        top_k_filter(&mut scores, 2, 1).unwrap();
        assert!(scores[0].is_infinite() && scores[0].is_sign_negative());
        assert_eq!(scores[1], 4.0);
        assert_eq!(scores[2], 3.0);
        assert!(scores[3].is_infinite() && scores[3].is_sign_negative());
    }

    #[test]
    fn top_p_filter_keeps_the_probability_prefix_and_minimum_count() {
        let mut scores = vec![0.6_f32.ln(), 0.25_f32.ln(), 0.1_f32.ln(), 0.05_f32.ln()];
        top_p_filter(&mut scores, 0.5, 2).unwrap();
        assert!(scores[0].is_finite());
        assert!(scores[1].is_finite());
        assert!(scores[2].is_infinite() && scores[2].is_sign_negative());
        assert!(scores[3].is_infinite() && scores[3].is_sign_negative());
    }
}
