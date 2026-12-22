//! Numeric expressions and measurement phrases used by the English normalizer.

use super::number_text::comma_is_grouping;
use super::number_words;
use super::units::{magnitude_after, unit_after};

pub(super) use super::number_text::normalize_numbered_text;

/// Reads a number expression and any immediately attached percent or measurement unit.
pub(super) fn number_at(
    chars: &[char],
    start: usize,
    currency: Option<char>,
) -> Option<(usize, String)> {
    let (raw, mut end) = read_numeric(chars, start)?;
    let (ordinal_end, ordinal) = read_ordinal_suffix(chars, end);
    end = ordinal_end;

    let is_decade = !ordinal
        && chars.get(end).is_some_and(|c| c.eq_ignore_ascii_case(&'s'))
        && chars.get(end + 1).is_none_or(|c| !c.is_ascii_alphabetic())
        && raw.chars().all(|c| c.is_ascii_digit());
    let mut words = if is_decade {
        end += 1;
        number_words::decade_words(parse_integer(&raw)?)
    } else if ordinal {
        number_words::ordinal_words(parse_integer(&raw)?)
    } else {
        format_numeric(&raw, currency.is_some())
    };

    if chars.get(end) == Some(&'%') {
        words.push_str(" percent");
        return Some((end + 1, words));
    }
    if chars.get(end) == Some(&'°')
        && chars
            .get(end + 1)
            .is_some_and(|c| c.eq_ignore_ascii_case(&'f'))
    {
        words.push_str(" degrees Fahrenheit");
        return Some((end + 2, words));
    }
    if chars.get(end) == Some(&'°')
        && chars
            .get(end + 1)
            .is_some_and(|c| c.eq_ignore_ascii_case(&'c'))
    {
        words.push_str(" degrees Celsius");
        return Some((end + 2, words));
    }

    let (magnitude_end, magnitude) = magnitude_after(chars, end);
    if let Some(magnitude) = magnitude {
        end = magnitude_end;
        words.push(' ');
        words.push_str(magnitude);
    }
    if let Some(symbol) = currency {
        let singular = magnitude.is_none() && matches!(parse_decimal_value(&raw), Some(1.0));
        let unit = match symbol {
            '$' => {
                if singular {
                    "dollar"
                } else {
                    "dollars"
                }
            }
            '£' => {
                if singular {
                    "pound"
                } else {
                    "pounds"
                }
            }
            '€' => {
                if singular {
                    "euro"
                } else {
                    "euros"
                }
            }
            _ => "",
        };
        words.push(' ');
        words.push_str(unit);
        return Some((end, words));
    }
    if let Some((unit_end, unit_words)) = unit_after(chars, end, &raw) {
        end = unit_end;
        words.push(' ');
        words.push_str(&unit_words);
    }
    Some((end, words))
}

/// Reads digits and the separators that belong inside a number expression.
pub(super) fn read_numeric(chars: &[char], start: usize) -> Option<(String, usize)> {
    if !chars.get(start).is_some_and(char::is_ascii_digit) {
        return None;
    }
    let mut raw = String::new();
    let mut index = start;
    while chars.get(index).is_some_and(char::is_ascii_digit) {
        raw.push(chars[index]);
        index += 1;
    }
    loop {
        match chars.get(index).copied() {
            Some(',') if comma_is_grouping(chars, index) => {
                raw.push(',');
                index += 1;
                for _ in 0..3 {
                    raw.push(chars[index]);
                    index += 1;
                }
            }
            Some(separator @ ('.' | ':' | '/' | '-'))
                if chars.get(index + 1).is_some_and(char::is_ascii_digit) =>
            {
                raw.push(separator);
                index += 1;
                while chars.get(index).is_some_and(char::is_ascii_digit) {
                    raw.push(chars[index]);
                    index += 1;
                }
            }
            _ => break,
        }
    }
    Some((raw, index))
}

/// Returns a numeric value for decimal or grouped integer text.
pub(super) fn parse_integer(raw: &str) -> Option<u64> {
    raw.replace(',', "").parse().ok()
}

pub(super) fn read_ordinal_suffix(chars: &[char], end: usize) -> (usize, bool) {
    for suffix in ["st", "nd", "rd", "th"] {
        let suffix_chars: Vec<char> = suffix.chars().collect();
        if chars
            .get(end..end + suffix_chars.len())
            .is_some_and(|candidate| {
                candidate
                    .iter()
                    .zip(suffix_chars.iter())
                    .all(|(left, right)| left.eq_ignore_ascii_case(right))
            })
            && chars
                .get(end + suffix_chars.len())
                .is_none_or(|character| !character.is_ascii_alphabetic())
        {
            return (end + suffix_chars.len(), true);
        }
    }
    (end, false)
}

fn format_numeric(raw: &str, currency: bool) -> String {
    if let Some(date) = format_slash_date(raw) {
        return date;
    }
    if let Some(fraction) = format_fraction(raw) {
        return fraction;
    }
    if let Some(time_or_ratio) = format_colon(raw) {
        return time_or_ratio;
    }
    if let Some(range) = format_hyphenated_number(raw) {
        return range;
    }
    if raw.matches('.').count() > 1 {
        let mut parts = raw.split('.');
        let Some(first) = parts.next() else {
            return raw.to_owned();
        };
        let mut words = integer_component(first);
        for part in parts {
            words.push_str(" point ");
            words.push_str(&decimal_digits(part));
        }
        return words;
    }
    if let Some((whole, fractional)) = raw.split_once('.') {
        let mut words = integer_component(whole);
        let fraction = if currency {
            fractional.trim_end_matches('0')
        } else {
            fractional
        };
        if !fraction.is_empty() {
            words.push_str(" point ");
            words.push_str(&decimal_digits(fraction));
        }
        return words;
    }
    integer_or_year(raw)
}

fn format_slash_date(raw: &str) -> Option<String> {
    let mut parts = raw.split('/');
    let month = parse_integer(parts.next()?)?;
    let day = parse_integer(parts.next()?)?;
    let year = parse_integer(parts.next()?)?;
    if parts.next().is_some() || !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    Some(format!(
        "the {} of {} {}",
        number_words::ordinal_words(day),
        number_words::month_name(month)?,
        number_words::year_words(year)
    ))
}

fn format_fraction(raw: &str) -> Option<String> {
    let (numerator, denominator) = raw.split_once('/')?;
    if denominator.contains('/') || numerator.contains(',') || denominator.contains(',') {
        return None;
    }
    let numerator_value = parse_integer(numerator)?;
    let denominator_value = parse_integer(denominator)?;
    if denominator_value == 0 {
        return None;
    }
    let denominator_word = match denominator_value {
        2 => "half".to_owned(),
        4 => "quarter".to_owned(),
        value => number_words::ordinal_words(value),
    };
    let denominator_word = if numerator_value == 1 {
        denominator_word
    } else {
        format!("{denominator_word}s")
    };
    Some(format!(
        "{} {denominator_word}",
        integer_component(numerator)
    ))
}

fn format_colon(raw: &str) -> Option<String> {
    let (hour_raw, minute_raw) = raw.split_once(':')?;
    if minute_raw.contains(':') {
        return None;
    }
    let hour = parse_integer(hour_raw)?;
    let minute = parse_integer(minute_raw)?;
    if minute_raw.len() == 2 && hour <= 23 && minute <= 59 {
        if minute == 0 {
            return Some(format!("{} o'clock", number_words::integer_words(hour)));
        }
        if minute < 10 {
            return Some(format!(
                "{} o {}",
                number_words::integer_words(hour),
                number_words::integer_words(minute)
            ));
        }
        return Some(format!(
            "{} {}",
            number_words::integer_words(hour),
            number_words::integer_words(minute)
        ));
    }
    Some(format!(
        "{} to {}",
        integer_component(hour_raw),
        integer_component(minute_raw)
    ))
}

fn format_hyphenated_number(raw: &str) -> Option<String> {
    let (left, right) = raw.split_once('-')?;
    if right.contains('-') {
        return None;
    }
    let left_value = parse_integer(left)?;
    let right_value = parse_integer(right)?;
    // A rising pair is a range ("pages 10-20"); a leading zero marks a phone-like number.
    let range = left_value < right_value && !right.starts_with('0');
    if range || (left_value <= 9 && right_value <= 9) {
        Some(format!(
            "{} to {}",
            number_words::integer_words(left_value),
            number_words::integer_words(right_value)
        ))
    } else {
        Some(format!(
            "{} negative {}",
            integer_component(left),
            integer_component(right)
        ))
    }
}

fn integer_component(raw: &str) -> String {
    if raw.len() > 1 && raw.starts_with('0') {
        let rest = raw.trim_start_matches('0');
        if rest.is_empty() {
            return "zero".to_owned();
        }
        return match parse_integer(rest) {
            Some(value) => format!("oh {}", number_words::integer_words(value)),
            None => raw.to_owned(),
        };
    }
    integer_or_year(raw)
}

fn integer_or_year(raw: &str) -> String {
    let Some(value) = parse_integer(raw) else {
        return raw.to_owned();
    };
    if !raw.contains(',') && raw.len() == 4 && (1000..=2099).contains(&value) {
        number_words::year_words(value)
    } else {
        number_words::integer_words(value)
    }
}

fn decimal_digits(raw: &str) -> String {
    raw.chars()
        .map(|digit| match digit {
            '0' => "oh",
            '1' => "one",
            '2' => "two",
            '3' => "three",
            '4' => "four",
            '5' => "five",
            '6' => "six",
            '7' => "seven",
            '8' => "eight",
            '9' => "nine",
            _ => "",
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn parse_decimal_value(raw: &str) -> Option<f64> {
    raw.replace(',', "").parse().ok()
}
