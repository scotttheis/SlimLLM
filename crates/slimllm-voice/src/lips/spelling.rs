//! A guess at how an unknown word (a name, mostly) sounds from how it is written. The mouth
//! only needs it to be roughly right.

use super::sound;

/// Longest first; the sounds are separated by spaces.
const RULES: [(&str, &str); 68] = [
    ("tion", "SH AH N"),
    ("sion", "ZH AH N"),
    ("ture", "CH ER"),
    ("ough", "AO"),
    ("augh", "AO"),
    ("eigh", "EY"),
    ("igh", "AY"),
    ("tch", "CH"),
    ("dge", "JH"),
    ("sch", "SH"),
    ("ch", "CH"),
    ("sh", "SH"),
    ("th", "TH"),
    ("ph", "F"),
    ("wh", "W"),
    ("ck", "K"),
    ("ng", "NG"),
    ("qu", "K W"),
    ("kn", "N"),
    ("wr", "R"),
    ("gh", "G"),
    ("ee", "IY"),
    ("ea", "IY"),
    ("ie", "IY"),
    ("ei", "EY"),
    ("ey", "IY"),
    ("ai", "EY"),
    ("ay", "EY"),
    ("oo", "UW"),
    ("ou", "AW"),
    ("ow", "OW"),
    ("oa", "OW"),
    ("oi", "OY"),
    ("oy", "OY"),
    ("au", "AO"),
    ("aw", "AO"),
    ("ew", "UW"),
    ("ue", "UW"),
    ("er", "ER"),
    ("ir", "ER"),
    ("ur", "ER"),
    ("ar", "AA R"),
    ("or", "AO R"),
    ("a", "AE"),
    ("b", "B"),
    ("c", "K"),
    ("d", "D"),
    ("e", "EH"),
    ("f", "F"),
    ("g", "G"),
    ("h", "HH"),
    ("i", "IH"),
    ("j", "JH"),
    ("k", "K"),
    ("l", "L"),
    ("m", "M"),
    ("n", "N"),
    ("o", "AA"),
    ("p", "P"),
    ("q", "K"),
    ("r", "R"),
    ("s", "S"),
    ("t", "T"),
    ("u", "AH"),
    ("v", "V"),
    ("w", "W"),
    ("x", "K S"),
    ("z", "Z"),
];

/// Vowels that say their name before a consonant and a silent e ("make").
fn long(letter: u8) -> Option<&'static str> {
    Some(match letter {
        b'a' => "EY",
        b'e' => "IY",
        b'i' | b'y' => "AY",
        b'o' => "OW",
        b'u' => "UW",
        _ => return None,
    })
}

fn vowel(letter: u8) -> bool {
    b"aeiouy".contains(&letter)
}

/// The sounds of `word`, which is in small letters.
#[must_use]
pub fn guess(word: &str) -> Vec<u8> {
    let bytes = word.as_bytes();
    let mut said: Vec<&str> = Vec::new();
    let mut at = 0;
    while let Some(&letter) = bytes.get(at) {
        let rest = &bytes[at..];
        let (sounds, length) = if let [v, c, b'e'] = rest
            && !vowel(*c)
            && let Some(sound) = long(*v)
        {
            (sound, 1)
        } else if rest == b"e" && at > 1 {
            ("", 1) // silent
        } else if letter == b'y' {
            let start = at == 0;
            (if start { "Y" } else { "IY" }, 1)
        } else if letter == b'c' && matches!(rest.get(1), Some(b'e' | b'i' | b'y')) {
            ("S", 1)
        } else if at > 0 && letter == bytes[at - 1] && !vowel(letter) {
            ("", 1) // a doubled letter is one sound
        } else {
            let rule = RULES
                .iter()
                .find(|(from, _)| rest.starts_with(from.as_bytes()));
            rule.map_or(("", 1), |(from, sounds)| (*sounds, from.len()))
        };
        said.extend(sounds.split_whitespace());
        at += length;
    }
    said.into_iter().filter_map(sound).collect()
}
