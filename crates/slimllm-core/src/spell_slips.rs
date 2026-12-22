//! Small word helpers for `spell.rs`: accents, capitals, typing slips and one-change edits.

const ALPHABET: &str = "abcdefghijklmnopqrstuvwxyz'";

/// Common Latin accents removed ("café" -> "cafe", "Naïve" -> "Naive").
pub(super) fn without_accents(word: &str) -> String {
    word.chars()
        .map(|c| {
            let lower = c.to_lowercase().next().unwrap_or(c);
            let plain = match lower {
                'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'ç' => 'c',
                'è' | 'é' | 'ê' | 'ë' => 'e',
                'ì' | 'í' | 'î' | 'ï' => 'i',
                'ñ' => 'n',
                'ò' | 'ó' | 'ô' | 'õ' | 'ö' => 'o',
                'ù' | 'ú' | 'û' | 'ü' => 'u',
                'ý' | 'ÿ' => 'y',
                _ => return c,
            };
            if c.is_uppercase() {
                plain.to_ascii_uppercase()
            } else {
                plain
            }
        })
        .collect()
}

/// How likely a typing slip turns `meant` into `typed`, lower is likelier: two neighbours
/// swapped ("teh"), a doubled letter typed once ("mesage") or twice ("writting"), another
/// letter left out or added, then anything else (a wrong letter, or two changes).
pub(super) fn slip(meant: &str, typed: &str) -> u8 {
    if is_swap(meant, typed) {
        return 0;
    }
    if let Some(doubled) = one_letter_more(meant, typed) {
        return if doubled { 1 } else { 3 };
    }
    if let Some(doubled) = one_letter_more(typed, meant) {
        return if doubled { 2 } else { 4 };
    }
    5
}

/// When `long` is `short` with one letter added, whether that letter repeats a neighbour.
fn one_letter_more(long: &str, short: &str) -> Option<bool> {
    let (long, short): (Vec<char>, Vec<char>) = (long.chars().collect(), short.chars().collect());
    if long.len() != short.len() + 1 {
        return None;
    }
    let mut found = None;
    for skip in 0..long.len() {
        let rest = long
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != skip)
            .map(|(_, c)| c);
        if rest.eq(short.iter()) {
            let doubled = (skip > 0 && long[skip - 1] == long[skip])
                || long.get(skip + 1) == Some(&long[skip]);
            found = Some(found.unwrap_or(false) || doubled);
        }
    }
    found
}

/// `a` is `b` with two neighbouring letters swapped.
fn is_swap(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len() != b.len() {
        return false;
    }
    let diff: Vec<usize> = (0..a.len()).filter(|&i| a[i] != b[i]).collect();
    diff.len() == 2
        && diff[1] == diff[0] + 1
        && a[diff[0]] == b[diff[1]]
        && a[diff[1]] == b[diff[0]]
}

pub(super) fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// Every string one change away from `word` (lowercase letters and the apostrophe).
pub(super) fn edits(word: &str) -> Vec<String> {
    let chars: Vec<char> = word.chars().collect();
    let mut out = Vec::with_capacity(chars.len() * 56 + 28);
    let joined = |parts: &[char]| parts.iter().collect::<String>();
    for i in 0..chars.len() {
        let mut v = chars.clone();
        v.remove(i);
        out.push(joined(&v));
        if i + 1 < chars.len() {
            let mut v = chars.clone();
            v.swap(i, i + 1);
            out.push(joined(&v));
        }
        for c in ALPHABET.chars() {
            if c != chars[i] {
                let mut v = chars.clone();
                v[i] = c;
                out.push(joined(&v));
            }
        }
    }
    for i in 0..=chars.len() {
        for c in ALPHABET.chars() {
            let mut v = chars.clone();
            v.insert(i, c);
            out.push(joined(&v));
        }
    }
    out
}
