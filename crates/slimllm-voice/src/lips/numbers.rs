//! Numbers and signs written out as they are read: "$5" is "five dollars".

const ONES: [&str; 20] = [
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
const GROUPS: [(u64, &str); 4] = [
    (1_000_000_000_000, "trillion"),
    (1_000_000_000, "billion"),
    (1_000_000, "million"),
    (1_000, "thousand"),
];

/// A whole number in words.
#[must_use]
pub fn whole(number: u64) -> String {
    let small = |n: u64| usize::try_from(n).unwrap_or(0);
    let with = |head: String, rest: u64| match rest {
        0 => head,
        rest => format!("{head} {}", whole(rest)),
    };
    for (size, name) in GROUPS {
        if number >= size {
            return with(format!("{} {name}", whole(number / size)), number % size);
        }
    }
    match number {
        0..20 => ONES[small(number)].into(),
        20..100 => with(TENS[small(number / 10)].into(), number % 10),
        _ => with(
            format!("{} hundred", ONES[small(number / 100)]),
            number % 100,
        ),
    }
}

/// 1984 is "nineteen eighty four".
fn year(number: u64) -> String {
    let (first, last) = (number / 100, number % 100);
    match last {
        0 => format!("{} hundred", whole(first)),
        1..10 => format!("{} oh {}", whole(first), whole(last)),
        _ => format!("{} {}", whole(first), whole(last)),
    }
}

fn digits(text: &str) -> String {
    let each = text.bytes().filter(u8::is_ascii_digit);
    let words: Vec<&str> = each.map(|d| ONES[usize::from(d - b'0')]).collect();
    words.join(" ")
}

/// "third" from "three".
fn ordinal(number: u64) -> String {
    let words = whole(number);
    let (head, last) = match words.rsplit_once(' ') {
        Some((head, last)) => (format!("{head} "), last),
        None => (String::new(), words.as_str()),
    };
    let last = match last {
        "one" => "first".into(),
        "two" => "second".into(),
        "three" => "third".into(),
        "five" => "fifth".into(),
        "eight" => "eighth".into(),
        "nine" => "ninth".into(),
        "twelve" => "twelfth".into(),
        other => match other.strip_suffix('y') {
            Some(ten) => format!("{ten}ieth"),
            None => format!("{other}th"),
        },
    };
    head + &last
}

/// A run of digits with commas, points or a colon in it.
fn number(text: &str) -> String {
    if let Some((hour, minute)) = text.split_once(':') {
        let minute = match minute {
            "00" => String::new(),
            m if m.starts_with('0') => format!("oh {}", number(&m[1..])),
            m => number(m),
        };
        return format!("{} {minute}", number(hour));
    }
    let plain = text.replace(',', "");
    let mut parts = plain.split('.');
    let first = parts.next().unwrap_or_default();
    let mut said = match first.parse::<u64>() {
        Ok(n) if first.len() == 4 && !text.contains([',', '.']) && (1100..2000).contains(&n) => {
            year(n)
        }
        Ok(n) if n < 1_000_000_000_000_000 && (n == 0 || !first.starts_with('0')) => whole(n),
        _ => digits(first),
    };
    for part in parts {
        said = format!("{said} point {}", digits(part));
    }
    said
}

/// `text` with every number and sign as words.
#[must_use]
pub fn in_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    let mut dollars = false;
    while let Some(c) = rest.chars().next() {
        if !c.is_ascii_digit() {
            rest = &rest[c.len_utf8()..];
            dollars = c == '$';
            match c {
                '%' => out.push_str(" percent "),
                '&' => out.push_str(" and "),
                '$' => {}
                _ => out.push(c),
            }
            continue;
        }
        let end = rest
            .find(|c: char| !(c.is_ascii_digit() || ",.:".contains(c)))
            .unwrap_or(rest.len());
        let found = rest[..end].trim_end_matches([',', '.', ':']);
        rest = &rest[found.len()..];
        let suffix = ["st", "nd", "rd", "th"]
            .into_iter()
            .find(|s| rest.starts_with(s) && !rest[2..].starts_with(char::is_alphanumeric));
        let said = match (suffix, found.replace(',', "").parse()) {
            (Some(_), Ok(n)) => {
                rest = &rest[2..];
                ordinal(n)
            }
            _ => number(found),
        };
        out.push(' ');
        out.push_str(&said);
        if dollars {
            out.push_str(" dollars");
        }
        dollars = false;
        out.push(' ');
    }
    out
}
