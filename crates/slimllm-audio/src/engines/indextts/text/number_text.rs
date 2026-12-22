//! Text scanning around English TN number expressions.

use super::number_words;
use super::numbers::{number_at, parse_integer, read_numeric, read_ordinal_suffix};

/// Applies the English TN number rules to a line known to contain a digit.
pub(super) fn normalize_numbered_text(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut output = String::with_capacity(input.len() + 32);
    let mut index = 0;

    while index < chars.len() {
        if let Some((end, words)) = short_decade_at(&chars, index) {
            output.push_str(&words);
            index = end;
            continue;
        }
        if matches!(chars[index], '$' | '£' | '€')
            && chars.get(index + 1).is_some_and(char::is_ascii_digit)
            && let Some((end, words)) = number_at(&chars, index + 1, Some(chars[index]))
        {
            output.push_str(&words);
            index = end;
            continue;
        }
        if chars[index] == '#'
            && chars.get(index + 1).is_some_and(char::is_ascii_digit)
            && let Some((end, words)) = number_at(&chars, index + 1, None)
        {
            append_word_operator(&mut output, "number", false);
            output.push_str(&words);
            index = end;
            continue;
        }
        if chars[index] == '-'
            && chars.get(index + 1).is_some_and(char::is_ascii_digit)
            && let Some((end, words)) = number_at(&chars, index + 1, None)
        {
            output.push_str("negative ");
            output.push_str(&words);
            index = end;
            continue;
        }
        if chars[index].is_ascii_digit()
            && let Some((end, words)) = number_at(&chars, index, None)
        {
            output.push_str(&words);
            index = end;
            continue;
        }
        if let Some((end, replacement)) = abbreviation_at(&chars, index) {
            output.push_str(replacement);
            index = end;
            continue;
        }
        if is_word_char(chars[index]) {
            let word_end = read_word_end(&chars, index);
            if let Some((end, replacement)) = month_date_at(&chars, index, word_end) {
                output.push_str(&replacement);
                index = end;
                continue;
            }
            output.extend(chars[index..word_end].iter().copied());
            index = word_end;
            continue;
        }

        match chars[index] {
            '&' => append_word_operator(
                &mut output,
                "and",
                chars
                    .get(index + 1)
                    .is_some_and(|character| character.is_whitespace()),
            ),
            '+' => append_word_operator(
                &mut output,
                "plus",
                chars
                    .get(index + 1)
                    .is_some_and(|character| character.is_whitespace()),
            ),
            '=' => append_word_operator(
                &mut output,
                "equals",
                chars
                    .get(index + 1)
                    .is_some_and(|character| character.is_whitespace()),
            ),
            ' ' | '\t' | '\r' | '\n' => output.push(chars[index]),
            punctuation @ (',' | '.' | ':' | ';' | '!' | '?') => {
                let followed_by_quote = chars.get(index + 1).is_some_and(is_quote);
                append_punctuation(
                    &mut output,
                    &punctuation.to_string(),
                    true,
                    !followed_by_quote,
                );
            }
            '-' | '—' | '–' => {
                if chars[index] == '-' && chars.get(index + 1) == Some(&'-') {
                    append_punctuation(&mut output, "--", true, true);
                    index += 1;
                } else if chars[index] == '-'
                    && index > 0
                    && chars[index - 1].is_alphabetic()
                    && chars
                        .get(index + 1)
                        .is_some_and(|character| character.is_alphabetic())
                {
                    output.push('-');
                } else {
                    append_punctuation(&mut output, &chars[index].to_string(), true, true);
                }
            }
            quote @ ('\'' | '"' | '‘' | '’' | '“' | '”' | '（' | '）' | '(' | ')' | '[' | ']'
            | '《' | '》' | '【' | '】' | '「' | '」') => {
                let previous_is_word = index > 0 && is_word_char(chars[index - 1]);
                let next_is_word = chars.get(index + 1).is_some_and(|next| is_word_char(*next));
                let previous_is_nonspace = index > 0 && !chars[index - 1].is_whitespace();
                let next_is_nonspace = chars
                    .get(index + 1)
                    .is_some_and(|next| !next.is_whitespace());
                let closing = previous_is_nonspace && !next_is_nonspace;
                let internal_apostrophe = previous_is_word && next_is_word;
                let previous_is_punctuation =
                    index > 0 && matches!(chars[index - 1], '.' | ',' | ':' | ';' | '!' | '?');
                let add_leading = !previous_is_punctuation
                    && !output.chars().last().is_some_and(char::is_whitespace);
                append_punctuation(
                    &mut output,
                    &quote.to_string(),
                    add_leading,
                    !closing || internal_apostrophe,
                );
            }
            other => output.push(other),
        }
        index += 1;
    }

    output.trim().to_owned()
}

fn month_date_at(chars: &[char], start: usize, word_end: usize) -> Option<(usize, String)> {
    let month: String = chars[start..word_end].iter().collect();
    // Lower-case "march 20 miles" or "may 5 of us" is not a date.
    if !month.starts_with(char::is_uppercase) {
        return None;
    }
    let month_number = number_words::month_number(&month)?;
    let mut number_start = word_end;
    if !chars
        .get(number_start)
        .is_some_and(|character| character.is_whitespace())
    {
        return None;
    }
    while chars
        .get(number_start)
        .is_some_and(|character| character.is_whitespace())
    {
        number_start += 1;
    }
    let (day_raw, day_end) = read_numeric(chars, number_start)?;
    if day_raw
        .chars()
        .any(|c| matches!(c, '.' | ',' | '/' | ':' | '-'))
    {
        return None;
    }
    let day = parse_integer(&day_raw)?;
    if !(1..=31).contains(&day) {
        return None;
    }
    let (end, _) = read_ordinal_suffix(chars, day_end);
    let day_words = number_words::ordinal_words(day);
    if month_number == 5 {
        Some((end, format!("{month} {day_words}")))
    } else {
        let month_name = number_words::month_name(month_number)?;
        let mut replacement = format!("the {day_words} of {month_name}");
        if let Some((date_end, year_words)) = date_year_after_comma(chars, end) {
            replacement.push_str(" , ");
            replacement.push_str(&year_words);
            let date_end = match chars.get(date_end) {
                Some('.') => {
                    replacement.push('.');
                    date_end + 1
                }
                Some(',') => {
                    replacement.push(',');
                    date_end + 1
                }
                _ => date_end,
            };
            Some((date_end, replacement))
        } else {
            Some((end, replacement))
        }
    }
}

fn date_year_after_comma(chars: &[char], day_end: usize) -> Option<(usize, String)> {
    let mut comma_index = day_end;
    while chars
        .get(comma_index)
        .is_some_and(|character| character.is_whitespace())
    {
        comma_index += 1;
    }
    if chars.get(comma_index) != Some(&',') {
        return None;
    }

    let mut year_start = comma_index + 1;
    while chars
        .get(year_start)
        .is_some_and(|character| character.is_whitespace())
    {
        year_start += 1;
    }
    let (raw_year, year_end) = read_numeric(chars, year_start)?;
    if raw_year.len() != 4 || !raw_year.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let year = parse_integer(&raw_year)?;
    if !(1000..=2099).contains(&year) {
        return None;
    }
    Some((year_end, number_words::year_words(year)))
}

fn short_decade_at(chars: &[char], index: usize) -> Option<(usize, String)> {
    if !matches!(chars.get(index), Some(&'\'') | Some(&'’'))
        || !chars.get(index + 1).is_some_and(char::is_ascii_digit)
    {
        return None;
    }
    let (raw, mut end) = read_numeric(chars, index + 1)?;
    if raw.chars().any(|c| !c.is_ascii_digit())
        || !chars.get(end).is_some_and(|c| c.eq_ignore_ascii_case(&'s'))
        || chars.get(end + 1).is_some_and(char::is_ascii_alphabetic)
    {
        return None;
    }
    end += 1;
    Some((end, number_words::decade_words(parse_integer(&raw)?)))
}

fn abbreviation_at(chars: &[char], start: usize) -> Option<(usize, &'static str)> {
    for (abbreviation, output) in [
        ("a.m.", "AM"),
        ("p.m.", "PM"),
        ("dr.", "doctor"),
        ("no.", "Number."),
    ] {
        let expected: Vec<char> = abbreviation.chars().collect();
        let matches = chars
            .get(start..start + expected.len())
            .is_some_and(|candidate| {
                candidate
                    .iter()
                    .zip(expected.iter())
                    .all(|(left, right)| left.eq_ignore_ascii_case(right))
            });
        // "no." is "Number." only before a figure; elsewhere it is the word "no".
        let figure_follows = || {
            chars[start + expected.len()..]
                .iter()
                .find(|character| !character.is_whitespace())
                .is_some_and(char::is_ascii_digit)
        };
        if matches && (abbreviation != "no." || figure_follows()) {
            return Some((start + expected.len(), output));
        }
    }
    None
}

pub(super) fn read_word_end(chars: &[char], start: usize) -> usize {
    let mut end = start;
    while chars
        .get(end)
        .is_some_and(|character| is_word_char(*character))
    {
        end += 1;
    }
    end
}

pub(super) fn comma_is_grouping(chars: &[char], index: usize) -> bool {
    chars.get(index + 1).is_some_and(char::is_ascii_digit)
        && (1..=3).all(|offset| chars.get(index + offset).is_some_and(char::is_ascii_digit))
        && chars
            .get(index + 4)
            .is_none_or(|character| !character.is_ascii_digit())
}

fn is_word_char(character: char) -> bool {
    character.is_alphabetic() || character == '_'
}

fn is_quote(character: &char) -> bool {
    matches!(character, '\'' | '"' | '‘' | '’' | '“' | '”')
}

fn append_word_operator(output: &mut String, word: &str, next_is_whitespace: bool) {
    if !output.chars().last().is_some_and(char::is_whitespace) {
        output.push(' ');
    }
    output.push_str(word);
    if !next_is_whitespace {
        output.push(' ');
    }
}

fn append_punctuation(
    output: &mut String,
    punctuation: &str,
    add_leading: bool,
    add_trailing: bool,
) {
    if add_leading && !output.is_empty() {
        output.push(' ');
    }
    output.push_str(punctuation);
    if add_trailing {
        output.push(' ');
    }
}

#[cfg(test)]
mod tests {
    use super::normalize_numbered_text;
    use crate::engines::indextts::text::numbers::number_at;

    #[test]
    fn book_prose_is_not_mistaken_for_numbers_or_dates() {
        assert_eq!(
            normalize_numbered_text("At 9 he said no."),
            "At nine he said no ."
        );
        assert_eq!(
            normalize_numbered_text("They march 20 miles"),
            "They march twenty miles"
        );
        assert_eq!(
            normalize_numbered_text("pages 10-20"),
            "pages ten to twenty"
        );
    }

    #[test]
    fn decade_suffix_is_spoken_as_a_decade() {
        let chars: Vec<char> = "1980s and the '90s".chars().collect();
        assert_eq!(
            number_at(&chars, 0, None),
            Some((5, "nineteen eighties".to_owned()))
        );
        assert_eq!(
            normalize_numbered_text("1980s and the '90s"),
            "nineteen eighties and the nineties"
        );
    }
}
