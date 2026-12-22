//! English text normalization and token-aware segment splitting.

use super::numbers;

/// Runs the English front.py rules: strip, the supported `'s` contraction, wetext TN when
/// digits are present, and the final character replacement map.
pub(super) fn english_normalize(input: &str) -> String {
    let contracted = expand_contractions(input);
    let stripped = contracted.trim();
    let normalized = if stripped.chars().any(|character| character.is_ascii_digit()) {
        numbers::normalize_numbered_text(stripped)
    } else {
        stripped.to_owned()
    };
    replace_char_representations(&normalized)
}

/// Mirrors front.py's delimiter priority and quote handling, then merges adjacent pieces to the
/// requested token limit where possible.
pub(super) fn split_segments(tokens: &[String], max_tokens: usize) -> Vec<Vec<String>> {
    if tokens.is_empty() || max_tokens == 0 {
        return Vec::new();
    }

    split_segments_by_token(tokens, &[".", "!", "?", "▁.", "▁?", "▁..."], max_tokens)
}

fn split_segments_by_token(
    tokens: &[String],
    split_tokens: &[&str],
    max_tokens: usize,
) -> Vec<Vec<String>> {
    let mut segments = Vec::new();
    let mut current = Vec::new();
    let mut current_len = 0;
    for (index, token) in tokens.iter().enumerate() {
        current.push(token.clone());
        current_len += 1;

        let sub_segments = if !split_tokens.contains(&",")
            && !split_tokens.contains(&"▁,")
            && current
                .iter()
                .any(|token| matches!(token.as_str(), "," | "▁,"))
        {
            Some(split_segments_by_token(&current, &[",", "▁,"], max_tokens))
        } else if !split_tokens.contains(&"-") && current.iter().any(|token| token == "-") {
            Some(split_segments_by_token(&current, &["-"], max_tokens))
        } else if current_len <= max_tokens {
            if split_tokens.contains(&token.as_str()) && current_len > 2 {
                if let Some(next) = tokens.get(index + 1)
                    && matches!(next.as_str(), "'" | "▁'")
                {
                    // Match front.py: the closing quote is appended here and then again when
                    // the loop reaches it, so the returned segment includes it twice.
                    current.push(next.clone());
                }
                segments.push(std::mem::take(&mut current));
                current_len = 0;
            }
            continue;
        } else {
            Some(current.chunks(max_tokens).map(<[String]>::to_vec).collect())
        };

        if let Some(sub_segments) = sub_segments {
            segments.extend(sub_segments);
            current.clear();
            current_len = 0;
        }
    }
    if current_len > 0 {
        segments.push(current);
    }

    let mut merged = Vec::<Vec<String>>::new();
    let mut total_tokens = 0;
    for segment in segments {
        total_tokens += segment.len();
        if segment.is_empty() {
            continue;
        }
        if let Some(previous) = merged.last_mut()
            && previous.len() + segment.len() <= max_tokens
            && total_tokens > 0
        {
            previous.extend(segment);
        } else {
            merged.push(segment);
        }
    }
    merged
}

fn expand_contractions(input: &str) -> String {
    const FORMS: [&str; 12] = [
        "what", "where", "who", "which", "how", "there", "here", "it", "she", "he", "that", "this",
    ];
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::with_capacity(input.len() + 8);
    let mut index = 0;
    while index < chars.len() {
        let matched = FORMS.iter().find_map(|form| {
            let end = index + form.chars().count();
            let matches = chars.get(index..end).is_some_and(|candidate| {
                candidate
                    .iter()
                    .zip(form.chars())
                    .all(|(left, right)| left.eq_ignore_ascii_case(&right))
            });
            (matches
                && chars.get(end) == Some(&'\'')
                && chars
                    .get(end + 1)
                    .is_some_and(|suffix| suffix.eq_ignore_ascii_case(&'s')))
            .then_some(end + 2)
        });
        if let Some(end) = matched {
            output.extend(chars[index..end - 2].iter().copied());
            output.push_str(" is");
            index = end;
        } else {
            output.push(chars[index]);
            index += 1;
        }
    }
    output
}

fn replace_char_representations(input: &str) -> String {
    const REPLACEMENTS: [(&str, &str); 35] = [
        ("：", ","),
        ("；", ","),
        (";", ","),
        ("，", ","),
        ("。", "."),
        ("！", "!"),
        ("？", "?"),
        ("\n", " "),
        ("·", "-"),
        ("、", ","),
        ("...", "…"),
        (",,,", "…"),
        ("，，，", "…"),
        ("……", "…"),
        ("“", "'"),
        ("”", "'"),
        ("\"", "'"),
        ("‘", "'"),
        ("’", "'"),
        ("（", "'"),
        ("）", "'"),
        ("(", "'"),
        (")", "'"),
        ("《", "'"),
        ("》", "'"),
        ("【", "'"),
        ("】", "'"),
        ("[", "'"),
        ("]", "'"),
        ("—", "-"),
        ("～", "-"),
        ("~", "-"),
        ("「", "'"),
        ("」", "'"),
        (":", ","),
    ];
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        let remainder = &input[index..];
        if let Some((from, to)) = REPLACEMENTS
            .iter()
            .find(|(from, _)| remainder.starts_with(from))
        {
            output.push_str(to);
            index += from.len();
        } else if let Some(character) = remainder.chars().next() {
            output.push(character);
            index += character.len_utf8();
        } else {
            break;
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::{english_normalize, split_segments};

    #[test]
    fn keeps_word_hyphens_together_when_number_tn_runs() {
        assert_eq!(
            english_normalize("A 21-year-old with 20/20 vision."),
            "A twenty one - year-old with twenty twentieths vision ."
        );
    }

    #[test]
    fn replaces_front_py_corner_quotes_without_digits() {
        assert_eq!(english_normalize("「quoted text」"), "'quoted text'");
    }

    #[test]
    fn formats_calendar_years_without_duplicating_date_spacing() {
        assert_eq!(
            english_normalize("The treaty was signed on January 1st, 1801."),
            "The treaty was signed on the first of january , eighteen zero one."
        );
        assert_eq!(
            english_normalize("Come on March 3 or April 22nd, 2005."),
            "Come on the third of march or the twenty second of april , two thousand five."
        );
    }

    #[test]
    fn segmenter_retains_the_official_closing_quote_behavior() {
        let tokens = ["one", "two", "three", "!", "'", "next"]
            .map(str::to_owned)
            .to_vec();

        assert_eq!(
            split_segments(&tokens, 120),
            vec![
                ["one", "two", "three", "!", "'", "'", "next"]
                    .map(str::to_owned)
                    .to_vec()
            ]
        );
    }
}
