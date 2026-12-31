//! From written words to sounds: the CMU word list, and for words it lacks our own guesses.

use std::io::Read;

use ptts::preprocess::{Lang, Normalize};

use super::{SOUNDS, numbers, sound, spelling};
use crate::error::{Result, VoiceError};

/// A sorted list of lines `word SOUNDS`, one letter for each sound (see [`letter`]).
pub struct Words(Vec<u8>);

/// The letter a sound has in the packed list.
#[must_use]
pub fn letter(sound: u8) -> char {
    let first = if sound < 26 { b'A' } else { b'a' - 26 };
    char::from(first + sound)
}

fn from_letter(letter: u8) -> Option<u8> {
    let sound = match letter {
        b'A'..=b'Z' => letter - b'A',
        b'a'..=b'z' => letter - b'a' + 26,
        _ => return None,
    };
    (usize::from(sound) < SOUNDS.len()).then_some(sound)
}

/// Turns the CMU word list as published into the packed one.
#[must_use]
pub fn pack(cmu: &str) -> String {
    let mut lines: Vec<String> = cmu
        .lines()
        .filter_map(|line| {
            let line = line.split('#').next()?;
            let (word, sounds) = line.trim().split_once(' ')?;
            let plain = |c: char| c.is_ascii_lowercase() || c == '\'';
            // `word(2)` is another way to say it; the first one is the usual one.
            if !word.chars().all(plain) {
                return None;
            }
            let sounds: Option<String> = sounds
                .split_whitespace()
                .map(|s| sound(s.trim_end_matches(|c: char| c.is_ascii_digit())).map(letter))
                .collect();
            Some(format!("{word} {}", sounds?))
        })
        .collect();
    lines.sort_unstable();
    lines.join("\n") + "\n"
}

impl Words {
    pub fn built_in() -> Result<Self> {
        let packed: &[u8] = include_bytes!("../../assets/lips/words.gz");
        let mut list = Vec::new();
        flate2::read::GzDecoder::new(packed)
            .read_to_end(&mut list)
            .map_err(|e| VoiceError::Model(format!("the built-in word list is damaged: {e}")))?;
        Ok(Self(list))
    }

    #[must_use]
    pub fn new(packed: String) -> Self {
        Self(packed.into_bytes())
    }

    /// The sounds of a word in the list, in small letters.
    #[must_use]
    pub fn find(&self, word: &str) -> Option<Vec<u8>> {
        let list = &self.0;
        let (mut low, mut high) = (0, list.len());
        while low < high {
            let middle = usize::midpoint(low, high);
            let start = list[..middle].iter().rposition(|b| *b == b'\n');
            let start = start.map_or(0, |at| at + 1);
            let length = list[start..].iter().position(|b| *b == b'\n')?;
            let line = &list[start..start + length];
            let space = line.iter().position(|b| *b == b' ')?;
            match line[..space].cmp(word.as_bytes()) {
                std::cmp::Ordering::Equal => {
                    return line[space + 1..].iter().map(|b| from_letter(*b)).collect();
                }
                std::cmp::Ordering::Less => low = start + length + 1,
                std::cmp::Ordering::Greater => high = start,
            }
        }
        None
    }

    /// The sounds of each word of a sentence, as the voice reads it.
    #[must_use]
    pub fn sounds(&self, sentence: &str) -> Vec<Vec<u8>> {
        // The voice does this too, before it reads.
        let sentence = Normalize::for_lang(Lang::En).apply(sentence);
        let spoken = numbers::in_words(&sentence);
        spoken
            .split(|c: char| !(c.is_ascii_alphabetic() || c == '\''))
            .map(|word| word.trim_matches('\''))
            .filter(|word| !word.is_empty())
            .flat_map(|word| self.word(word))
            .collect()
    }

    /// One written word; sometimes it is said as several.
    fn word(&self, word: &str) -> Vec<Vec<u8>> {
        let small = word.to_ascii_lowercase();
        let shouted = word.len() > 1 && !word.contains(|c: char| c.is_ascii_lowercase());
        // Not "it" for IT, but the list has no "gpu" either.
        if let Some(sounds) = self.find(&small) {
            return vec![sounds];
        }
        let parts = by_capitals(word);
        if parts.len() > 1 {
            return parts.into_iter().flat_map(|part| self.word(part)).collect();
        }
        if shouted && word.len() <= 5 {
            return small.chars().filter_map(|c| self.name(c)).collect();
        }
        if let Some(owner) = small.strip_suffix("'s") {
            let mut sounds = self.word(owner);
            sounds.extend(sound("Z").map(|z| vec![z]));
            return vec![sounds.concat()];
        }
        vec![
            self.joined(&small)
                .unwrap_or_else(|| spelling::guess(&small)),
        ]
    }

    /// The name of a letter.
    fn name(&self, letter: char) -> Option<Vec<u8>> {
        match letter {
            'a' => Some(vec![sound("EY")?]),
            'a'..='z' => self.find(letter.encode_utf8(&mut [0; 4])),
            _ => None,
        }
    }

    /// Two known words written as one.
    fn joined(&self, word: &str) -> Option<Vec<u8>> {
        (3..word.len().saturating_sub(2)).rev().find_map(|at| {
            let (first, second) = word.split_at_checked(at)?;
            let mut sounds = self.find(first)?;
            sounds.extend(self.find(second)?);
            Some(sounds)
        })
    }
}

/// `SlimLLM` is `Slim` and `LLM`.
fn by_capitals(word: &str) -> Vec<&str> {
    let bytes = word.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    for at in 1..bytes.len() {
        let rises = bytes[at - 1].is_ascii_lowercase() && bytes[at].is_ascii_uppercase();
        let word_after = at - start > 1
            && bytes[at - 1].is_ascii_uppercase()
            && bytes[at].is_ascii_uppercase()
            && bytes.get(at + 1).is_some_and(u8::is_ascii_lowercase)
            && bytes.len() - at > 2;
        if rises || word_after {
            parts.push(&word[start..at]);
            start = at;
        }
    }
    parts.push(&word[start..]);
    parts
}
