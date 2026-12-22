//! Word error rate, used by the real-model acceptance tests and `voice transcribe --reference`.

/// Lower-cased words with punctuation removed (apostrophes stay).
pub fn normalize(text: &str) -> Vec<String> {
    text.to_lowercase()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect::<String>()
        .split_whitespace()
        .map(String::from)
        .collect()
}

/// Word error rate of `hypothesis` against `reference`, as a fraction (0.0 is perfect).
#[must_use]
pub fn word_error_rate(reference: &str, hypothesis: &str) -> f32 {
    let (r, h) = (normalize(reference), normalize(hypothesis));
    let mut d = vec![vec![0usize; h.len() + 1]; r.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=r.len() {
        for j in 1..=h.len() {
            let cost = usize::from(r[i - 1] != h[j - 1]);
            d[i][j] = (d[i - 1][j - 1] + cost)
                .min(d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1);
        }
    }
    d[r.len()][h.len()] as f32 / r.len().max(1) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_substitutions_insertions_and_deletions() {
        assert_eq!(word_error_rate("the quick fox", "The quick, fox!"), 0.0);
        assert!((word_error_rate("the quick fox", "the quack fox") - 1.0 / 3.0).abs() < 1e-6);
        assert!((word_error_rate("a b c d", "a b") - 0.5).abs() < 1e-6);
        assert_eq!(word_error_rate("", ""), 0.0);
    }
}
