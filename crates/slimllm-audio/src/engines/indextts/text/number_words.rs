//! Number-to-English word forms shared by date and measurement rules.

const SMALL: [&str; 20] = [
    "zero",
    "one",
    "two",
    "three",
    "four",
    "five",
    "six",
    "seven",
    "eight",
    "nine",
    "ten",
    "eleven",
    "twelve",
    "thirteen",
    "fourteen",
    "fifteen",
    "sixteen",
    "seventeen",
    "eighteen",
    "nineteen",
];
const TENS: [&str; 10] = [
    "", "", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
];
const ORDINAL_SMALL: [&str; 20] = [
    "zeroth",
    "first",
    "second",
    "third",
    "fourth",
    "fifth",
    "sixth",
    "seventh",
    "eighth",
    "ninth",
    "tenth",
    "eleventh",
    "twelfth",
    "thirteenth",
    "fourteenth",
    "fifteenth",
    "sixteenth",
    "seventeenth",
    "eighteenth",
    "nineteenth",
];

/// Speaks an integer using English cardinal words, including British-style hundreds.
pub(super) fn integer_words(value: u64) -> String {
    if value < 20 {
        return SMALL[value as usize].to_owned();
    }
    if value < 100 {
        let tens = value / 10;
        let ones = value % 10;
        return if ones == 0 {
            TENS[tens as usize].to_owned()
        } else {
            format!("{} {}", TENS[tens as usize], SMALL[ones as usize])
        };
    }

    const SCALES: [&str; 5] = ["", "thousand", "million", "billion", "trillion"];
    let mut groups = Vec::new();
    let mut remaining = value;
    let mut scale = 0;
    while remaining > 0 && scale < SCALES.len() {
        let group = remaining % 1000;
        if group > 0 {
            let mut words = under_thousand(group);
            if !SCALES[scale].is_empty() {
                words.push(' ');
                words.push_str(SCALES[scale]);
            }
            groups.push(words);
        }
        remaining /= 1000;
        scale += 1;
    }
    if remaining > 0 {
        return value.to_string();
    }
    groups.reverse();
    groups.join(" ")
}

/// Speaks an integer as an English ordinal.
pub(super) fn ordinal_words(value: u64) -> String {
    if value < 20 {
        return ORDINAL_SMALL[value as usize].to_owned();
    }
    if value < 100 {
        let tens = value / 10;
        let ones = value % 10;
        return if ones == 0 {
            match tens {
                2 => "twentieth".to_owned(),
                3 => "thirtieth".to_owned(),
                4 => "fortieth".to_owned(),
                5 => "fiftieth".to_owned(),
                6 => "sixtieth".to_owned(),
                7 => "seventieth".to_owned(),
                8 => "eightieth".to_owned(),
                9 => "ninetieth".to_owned(),
                _ => String::new(),
            }
        } else {
            format!("{} {}", TENS[tens as usize], ordinal_words(ones))
        };
    }
    if value < 1000 {
        let hundreds = value / 100;
        let remainder = value % 100;
        return if remainder == 0 {
            format!("{} hundredth", SMALL[hundreds as usize])
        } else {
            format!(
                "{} hundred and {}",
                SMALL[hundreds as usize],
                ordinal_words(remainder)
            )
        };
    }
    if value.is_multiple_of(1000) {
        return format!("{} thousandth", integer_words(value / 1000));
    }
    if value < 1_000_000 {
        return format!(
            "{} thousand and {}",
            integer_words(value / 1000),
            ordinal_words(value % 1000)
        );
    }
    format!("{}th", integer_words(value))
}

/// Uses the short spoken style used by the official English TN rules for years.
pub(super) fn year_words(year: u64) -> String {
    if year < 2000 {
        let first = integer_words(year / 100);
        let last = year % 100;
        return match last {
            0 => format!("{first} hundred"),
            1 => format!("{first} zero one"),
            2..=9 => format!("{first} oh {}", integer_words(last)),
            _ => format!("{first} {}", integer_words(last)),
        };
    }
    if year <= 2009 {
        return if year == 2000 {
            "two thousand".to_owned()
        } else {
            format!("two thousand {}", integer_words(year % 100))
        };
    }
    format!("twenty {}", integer_words(year % 100))
}

/// Names a decade written as a two- or four-digit year followed by `s`.
pub(super) fn decade_words(value: u64) -> String {
    if (1000..=1990).contains(&value) && value.is_multiple_of(10) {
        let decade = match value % 100 {
            0 => "hundreds".to_owned(),
            10 => "tens".to_owned(),
            remainder => decade_name(remainder),
        };
        return format!("{} {decade}", integer_words(value / 100));
    }
    if value < 100 {
        return decade_name(value);
    }
    format!("{}s", integer_words(value))
}

fn decade_name(value: u64) -> String {
    match value {
        20 => "twenties".to_owned(),
        30 => "thirties".to_owned(),
        40 => "forties".to_owned(),
        50 => "fifties".to_owned(),
        60 => "sixties".to_owned(),
        70 => "seventies".to_owned(),
        80 => "eighties".to_owned(),
        90 => "nineties".to_owned(),
        _ => format!("{}s", integer_words(value)),
    }
}

/// Returns a month number for a full English month name.
pub(super) fn month_number(month: &str) -> Option<u64> {
    match month.to_ascii_lowercase().as_str() {
        "january" => Some(1),
        "february" => Some(2),
        "march" => Some(3),
        "april" => Some(4),
        "may" => Some(5),
        "june" => Some(6),
        "july" => Some(7),
        "august" => Some(8),
        "september" => Some(9),
        "october" => Some(10),
        "november" => Some(11),
        "december" => Some(12),
        _ => None,
    }
}

/// Returns the lower-case English name of a calendar month.
pub(super) fn month_name(month: u64) -> Option<&'static str> {
    match month {
        1 => Some("january"),
        2 => Some("february"),
        3 => Some("march"),
        4 => Some("april"),
        5 => Some("may"),
        6 => Some("june"),
        7 => Some("july"),
        8 => Some("august"),
        9 => Some("september"),
        10 => Some("october"),
        11 => Some("november"),
        12 => Some("december"),
        _ => None,
    }
}

fn under_thousand(value: u64) -> String {
    let hundreds = value / 100;
    let remainder = value % 100;
    if hundreds == 0 {
        return integer_words(remainder);
    }
    if remainder == 0 {
        return format!("{} hundred", SMALL[hundreds as usize]);
    }
    format!(
        "{} hundred and {}",
        SMALL[hundreds as usize],
        integer_words(remainder)
    )
}

#[cfg(test)]
mod tests {
    use super::{decade_words, year_words};

    #[test]
    fn years_and_decades_use_the_reference_cardinal_forms() {
        assert_eq!(year_words(1800), "eighteen hundred");
        assert_eq!(decade_words(1980), "nineteen eighties");
        assert_eq!(decade_words(1990), "nineteen nineties");
    }
}
