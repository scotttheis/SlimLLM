//! Magnitude and measurement words that follow a number.

use super::number_text::read_word_end;
use super::numbers::parse_decimal_value;

pub(super) fn magnitude_after(chars: &[char], index: usize) -> (usize, Option<&'static str>) {
    let mut word_start = index;
    while chars
        .get(word_start)
        .is_some_and(|character| character.is_whitespace())
    {
        word_start += 1;
    }
    let word_end = read_word_end(chars, word_start);
    if word_end == word_start {
        return (index, None);
    }
    let word: String = chars[word_start..word_end].iter().collect();
    let magnitude = match word.to_ascii_lowercase().as_str() {
        "thousand" => "thousand",
        "million" => "million",
        "billion" => "billion",
        "trillion" => "trillion",
        _ => return (index, None),
    };
    (word_end, Some(magnitude))
}

pub(super) fn unit_after(chars: &[char], index: usize, raw: &str) -> Option<(usize, String)> {
    let mut word_start = index;
    while chars
        .get(word_start)
        .is_some_and(|character| character.is_whitespace())
    {
        word_start += 1;
    }
    let mut word_end = read_word_end(chars, word_start);
    if word_end == word_start {
        return None;
    }
    if chars.get(word_end) == Some(&'/') {
        word_end += 1;
        while chars.get(word_end).is_some_and(char::is_ascii_alphabetic) {
            word_end += 1;
        }
    }
    let unit: String = chars[word_start..word_end].iter().collect();
    let singular = matches!(parse_decimal_value(raw), Some(value) if value == 1.0);
    let spoken = match unit.to_ascii_lowercase().as_str() {
        "ft" => if singular { "foot" } else { "feet" }.to_owned(),
        "lb" | "lbs" => if singular { "pound" } else { "pounds" }.to_owned(),
        "km" => if singular { "kilometer" } else { "kilometers" }.to_owned(),
        "min" => if singular { "minute" } else { "minutes" }.to_owned(),
        "ml" => if singular {
            "milliliter"
        } else {
            "milliliters"
        }
        .to_owned(),
        "mph" => "miles per hour".to_owned(),
        "km/h" => format!(
            "{} per H",
            if singular { "kilometer" } else { "kilometers" }
        ),
        _ => return None,
    };
    Some((word_end, spoken))
}
