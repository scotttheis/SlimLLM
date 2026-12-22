//! Split imported text into paragraphs, sentences, or bounded narration lines.

use serde::{Deserialize, Serialize};

/// The boundaries used when turning imported text into narration lines.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SplitMode {
    Sentence,
    Paragraph,
}

/// Join physical lines inside paragraphs, then split at the requested boundaries.
#[must_use]
pub fn split_text(text: &str, mode: SplitMode) -> Vec<String> {
    let mut paragraphs = Vec::new();
    let mut paragraph = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            flush(&mut paragraph, &mut paragraphs);
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(line);
        }
    }
    flush(&mut paragraph, &mut paragraphs);
    match mode {
        SplitMode::Paragraph => paragraphs,
        SplitMode::Sentence => paragraphs.iter().flat_map(|p| sentences(p)).collect(),
    }
}

/// Pack sentences within a character limit, falling back to commas, spaces, and
/// finally Unicode character boundaries. A zero limit is treated as one character.
/// Short input is trimmed but otherwise preserved.
#[must_use]
pub fn split_long(text: &str, max_chars: usize) -> Vec<String> {
    let text = text.trim();
    if text.is_empty() {
        return Vec::new();
    }
    let max_chars = max_chars.max(1);
    if text.chars().count() <= max_chars {
        return vec![text.to_owned()];
    }

    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_chars = 0;
    for sentence in split_text(text, SplitMode::Sentence) {
        let sentence_chars = sentence.chars().count();
        if sentence_chars > max_chars {
            flush(&mut current, &mut lines);
            let mut parts = split_sentence(&sentence, max_chars);
            if let Some(last) = parts.pop() {
                lines.extend(parts);
                current_chars = last.chars().count();
                current = last;
            }
        } else {
            let separator = usize::from(!current.is_empty());
            if current_chars + separator + sentence_chars > max_chars {
                flush(&mut current, &mut lines);
                current_chars = 0;
            }
            if !current.is_empty() {
                current.push(' ');
                current_chars += 1;
            }
            current.push_str(&sentence);
            current_chars += sentence_chars;
        }
    }
    flush(&mut current, &mut lines);
    lines
}

fn flush(current: &mut String, lines: &mut Vec<String>) {
    if !current.is_empty() {
        lines.push(std::mem::take(current));
    }
}

fn terminal(character: char) -> bool {
    matches!(character, '.' | '!' | '?')
}

fn closer(character: char) -> bool {
    matches!(character, '\"' | '\'' | ')' | ']' | '}' | '’' | '”' | '»')
}

fn sentences(paragraph: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut start = 0;
    let mut characters = paragraph.char_indices().peekable();
    while let Some((punctuation_start, character)) = characters.next() {
        if !terminal(character) {
            continue;
        }
        let mut end = punctuation_start + character.len_utf8();
        let mut periods_only = character == '.';
        let mut run_length = 1;
        while let Some(&(index, character)) = characters.peek() {
            if !terminal(character) {
                break;
            }
            characters.next();
            end = index + character.len_utf8();
            periods_only &= character == '.';
            run_length += 1;
        }
        while let Some(&(index, character)) = characters.peek() {
            if !closer(character) {
                break;
            }
            characters.next();
            end = index + character.len_utf8();
        }
        if !characters.peek().is_some_and(|(_, c)| c.is_whitespace()) {
            continue;
        }
        if periods_only
            && ((run_length == 1 && period_exception(&paragraph[..punctuation_start]))
                || (run_length >= 3 && lowercase_continuation(&paragraph[end..])))
        {
            continue;
        }
        push_trimmed(&paragraph[start..end], &mut result);
        start = end;
    }
    let tail = paragraph[start..].trim();
    // Some EPUBs put a space before the final closing quote. Keep that quote
    // with its sentence rather than sending an unspeakable line to TTS.
    if !tail.is_empty()
        && tail.chars().all(closer)
        && let Some(previous) = result.last_mut()
    {
        previous.push(' ');
        previous.push_str(tail);
    } else {
        push_trimmed(tail, &mut result);
    }
    result
}

fn period_exception(before_period: &str) -> bool {
    let token = match before_period
        .rsplit(|c: char| !c.is_alphabetic() && c != '.')
        .next()
    {
        Some(token) => token,
        None => return false,
    };
    if matches!(
        token,
        "Mr" | "Mrs"
            | "Ms"
            | "Dr"
            | "Prof"
            | "Sr"
            | "Jr"
            | "St"
            | "vs"
            | "etc"
            | "e.g"
            | "i.e"
            | "Inc"
            | "Ltd"
            | "No"
    ) {
        return true;
    }
    let mut characters = token.chars();
    characters.next().is_some_and(char::is_uppercase) && characters.next().is_none()
}

fn lowercase_continuation(after_punctuation: &str) -> bool {
    after_punctuation
        .chars()
        .find(|c| {
            !c.is_whitespace() && !matches!(c, '\"' | '\'' | '(' | '[' | '{' | '‘' | '“' | '«')
        })
        .is_some_and(char::is_lowercase)
}

fn push_trimmed(text: &str, result: &mut Vec<String>) {
    let text = text.trim();
    if !text.is_empty() {
        result.push(text.to_owned());
    }
}

fn split_sentence(sentence: &str, max_chars: usize) -> Vec<String> {
    let mut result = Vec::new();
    let mut remaining = sentence.trim();
    while let Some((limit, next)) = remaining.char_indices().nth(max_chars) {
        let prefix = &remaining[..limit];
        let comma = prefix.char_indices().rev().find(|&(index, c)| {
            c == ','
                && !(remaining[..index]
                    .chars()
                    .next_back()
                    .is_some_and(|c| c.is_ascii_digit())
                    && remaining[index + 1..]
                        .chars()
                        .next()
                        .is_some_and(|c| c.is_ascii_digit()))
        });
        let boundary = comma.map(|(index, _)| index + 1).or_else(|| {
            if next.is_whitespace() {
                Some(limit)
            } else {
                prefix.rfind(char::is_whitespace).filter(|&index| index > 0)
            }
        });
        let end = match boundary {
            Some(end) => end,
            None => limit,
        };
        push_trimmed(&remaining[..end], &mut result);
        remaining = remaining[end..].trim_start();
    }
    push_trimmed(remaining, &mut result);
    result
}
