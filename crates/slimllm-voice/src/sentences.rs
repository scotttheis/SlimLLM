//! Cuts a streamed answer into sentences to speak (the design notes §3, Streaming speech).
//!
//! A sentence ends at `.`, `!`, `?` or `:` followed by whitespace (closing quotes and brackets
//! may sit between), or at a newline, but never before 20 characters. Text that runs past 300
//! characters without an ending is cut at its last comma, else its last space. "e.g.", "Dr.",
//! "3.5" and "1." never end a sentence. Every decision depends only on the text up to the
//! character after the ending, so feeding one character at a time gives exactly the same
//! sentences as feeding everything at once.

/// Shortest sentence that is spoken on its own; shorter ones join the next.
pub const MIN_SENTENCE_CHARS: usize = 20;
/// Longest piece that waits for a sentence ending.
pub const MAX_SENTENCE_CHARS: usize = 300;

const ABBREVIATIONS: &[&str] = &[
    "e.g", "i.e", "etc", "vs", "mr", "mrs", "ms", "dr", "prof", "st", "no", "fig", "approx", "inc",
    "ltd", "jr", "sr", "cf", "al", "u.s", "u.k", "a.m", "p.m",
];

#[derive(Debug, Default)]
pub struct SentenceSplitter {
    buffer: Vec<char>,
}

impl SentenceSplitter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds text and returns the sentences that are now complete.
    pub fn push(&mut self, text: &str) -> Vec<String> {
        self.buffer.extend(text.chars());
        let mut out = Vec::new();
        while let Some((end, skip)) = find_split(&self.buffer) {
            let rest = self.buffer.split_off(end + skip);
            let sentence = tidy(&self.buffer[..end]);
            self.buffer = rest;
            if !sentence.is_empty() {
                out.push(sentence);
            }
        }
        out
    }

    /// The end of the answer: whatever is left, however short.
    pub fn finish(&mut self) -> Option<String> {
        let rest = tidy(&self.buffer);
        self.buffer.clear();
        (!rest.is_empty()).then_some(rest)
    }

    /// Forgets everything waiting.
    pub fn clear(&mut self) {
        self.buffer.clear();
    }
}

fn tidy(chars: &[char]) -> String {
    let joined: String = chars
        .iter()
        .map(|c| if *c == '\n' || *c == '\r' { ' ' } else { *c })
        .collect();
    joined.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_ending(c: char) -> bool {
    matches!(c, '.' | '!' | '?' | ':')
}

fn is_closer(c: char) -> bool {
    matches!(c, '"' | '\'' | ')' | ']' | '”' | '’' | '*' | '_')
}

/// Where the first sentence ends: `(length of the sentence, characters to skip after it)`.
fn find_split(buf: &[char]) -> Option<(usize, usize)> {
    let limit = buf.len().min(MAX_SENTENCE_CHARS);
    let mut i = 0;
    while i < limit {
        let c = buf[i];
        if c == '\n' {
            if content_len(&buf[..i]) >= MIN_SENTENCE_CHARS {
                return Some((i, 1));
            }
        } else if is_ending(c) {
            // Take the whole run of endings and closers: `?!`, `..."`, `.)`.
            let mut j = i + 1;
            while j < buf.len() && (is_ending(buf[j]) || is_closer(buf[j])) {
                j += 1;
            }
            if j >= buf.len() {
                break; // cannot tell yet what follows
            }
            if buf[j].is_whitespace()
                && j <= MAX_SENTENCE_CHARS
                && content_len(&buf[..j]) >= MIN_SENTENCE_CHARS
                && !(j == i + 1 && c == '.' && is_abbreviation(&buf[..i]))
            {
                return Some((j, 1));
            }
            i = j;
            continue;
        }
        i += 1;
    }
    if buf.len() > MAX_SENTENCE_CHARS {
        return Some(long_cut(buf));
    }
    None
}

fn content_len(chars: &[char]) -> usize {
    chars.iter().filter(|c| !c.is_whitespace()).count()
}

/// The word just before a `.`: an abbreviation, a single initial, or a list number.
fn is_abbreviation(before: &[char]) -> bool {
    let start = before
        .iter()
        .rposition(|c| c.is_whitespace() || matches!(c, '(' | '[' | '"' | '\''))
        .map_or(0, |p| p + 1);
    let word: String = before[start..].iter().collect::<String>().to_lowercase();
    if word.is_empty() {
        return false;
    }
    word.chars().all(|c| c.is_ascii_digit())
        || word.chars().count() == 1 && word.chars().all(char::is_alphabetic)
        || ABBREVIATIONS.contains(&word.as_str())
}

/// Over-long text: cut after the last comma in the first 300 characters, else at the last
/// space, else hard at 300.
fn long_cut(buf: &[char]) -> (usize, usize) {
    let head = &buf[..MAX_SENTENCE_CHARS];
    if let Some(p) = head.iter().rposition(|c| *c == ',')
        && p >= MIN_SENTENCE_CHARS
    {
        return (p + 1, 0);
    }
    if let Some(p) = head.iter().rposition(|c| c.is_whitespace())
        && p >= MIN_SENTENCE_CHARS
    {
        return (p, 1);
    }
    (MAX_SENTENCE_CHARS, 0)
}

#[cfg(test)]
#[path = "sentences_tests.rs"]
mod tests;
