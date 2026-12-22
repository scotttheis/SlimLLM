//! A small Markdown reader for chat answers: the block kinds models actually write
//! (headings, bullet and numbered lists, quotes, rules, paragraphs) and the inline styles
//! (bold, italic, inline code, strikethrough). Fenced code blocks are split off earlier by the
//! feed. Pure parsing, no drawing, so it is tested without a screen; anything it does not
//! recognise stays as plain text, so nothing a model writes is ever hidden.

/// One line of an answer, classified.
#[derive(Debug, PartialEq, Eq)]
pub enum Block<'a> {
    /// `#` to `######`.
    Heading { level: u8, text: &'a str },
    /// `-`, `*` or `+` item; `depth` counts two-space indents.
    Bullet { depth: u8, text: &'a str },
    /// `1.` or `1)` item, with the number as written.
    Numbered {
        depth: u8,
        number: &'a str,
        text: &'a str,
    },
    /// `>` quote.
    Quote(&'a str),
    /// `---`, `***` or `___` alone on a line.
    Rule,
    /// An empty line between paragraphs.
    Blank,
    /// Anything else.
    Text(&'a str),
}

/// Classifies every line of `text`.
pub fn blocks(text: &str) -> Vec<Block<'_>> {
    text.lines().map(block).collect()
}

fn block(line: &str) -> Block<'_> {
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return Block::Blank;
    }
    let indent = line.len() - trimmed.len();
    let depth = u8::try_from(indent / 2).unwrap_or(u8::MAX).min(4);
    let compact: String = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    if compact.len() >= 3
        && (compact.chars().all(|c| c == '-')
            || compact.chars().all(|c| c == '*')
            || compact.chars().all(|c| c == '_'))
    {
        return Block::Rule;
    }
    let hashes = trimmed.bytes().take_while(|b| *b == b'#').count();
    if (1..=6).contains(&hashes) && trimmed[hashes..].starts_with(' ') {
        return Block::Heading {
            level: hashes as u8,
            text: trimmed[hashes..].trim(),
        };
    }
    for marker in ["- ", "* ", "+ "] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Block::Bullet {
                depth,
                text: rest.trim_start(),
            };
        }
    }
    let digits = trimmed.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=4).contains(&digits) {
        let rest = &trimmed[digits..];
        if rest.starts_with(". ") || rest.starts_with(") ") {
            return Block::Numbered {
                depth,
                number: &trimmed[..digits],
                text: rest[2..].trim_start(),
            };
        }
    }
    if let Some(rest) = trimmed.strip_prefix('>') {
        return Block::Quote(rest.trim_start());
    }
    Block::Text(line)
}

/// Inline style of a run of text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
}

/// Splits a line into runs with their styles. Markers that are never closed are kept as
/// written.
pub fn spans(text: &str) -> Vec<(String, Style)> {
    let mut out: Vec<(String, Style)> = Vec::new();
    let mut style = Style::default();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    let flush = |current: &mut String, style: Style, out: &mut Vec<(String, Style)>| {
        if !current.is_empty() {
            match out.last_mut() {
                Some((text, last)) if *last == style => text.push_str(current),
                _ => out.push((std::mem::take(current), style)),
            }
            current.clear();
        }
    };
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        // Inline code: everything up to the closing backtick is literal.
        if c == '`' {
            if let Some(end) = chars[i + 1..].iter().position(|&x| x == '`') {
                flush(&mut current, style, &mut out);
                let code: String = chars[i + 1..i + 1 + end].iter().collect();
                out.push((
                    code,
                    Style {
                        code: true,
                        ..style
                    },
                ));
                i += end + 2;
                continue;
            }
        } else if c == '\\' && next.is_some_and(|n| "*_`~\\".contains(n)) {
            current.push(next.unwrap_or_default());
            i += 2;
            continue;
        } else if (c == '*' || c == '_')
            && next == Some(c)
            // Bold, if it opens before a word and closes later, or closes an open run.
            && (style.bold || closes(&chars, i + 2, &[c, c]) && opens(&chars, i, 2))
        {
            flush(&mut current, style, &mut out);
            style.bold = !style.bold;
            i += 2;
            continue;
        } else if c == '~'
            && next == Some('~')
            && (style.strike || closes(&chars, i + 2, &['~', '~']))
        {
            flush(&mut current, style, &mut out);
            style.strike = !style.strike;
            i += 2;
            continue;
        } else if (c == '*' || (c == '_' && word_edge(&chars, i)))
            && (style.italic || closes(&chars, i + 1, &[c]) && opens(&chars, i, 1))
        {
            flush(&mut current, style, &mut out);
            style.italic = !style.italic;
            i += 1;
            continue;
        }
        current.push(c);
        i += 1;
    }
    flush(&mut current, style, &mut out);
    out
}

/// A marker opens only when text (not a space) follows it.
fn opens(chars: &[char], at: usize, width: usize) -> bool {
    chars.get(at + width).is_some_and(|c| !c.is_whitespace())
}

/// True when `marker` appears again later in the line, after some text.
fn closes(chars: &[char], from: usize, marker: &[char]) -> bool {
    let width = marker.len();
    (from + 1..=chars.len().saturating_sub(width))
        .any(|j| chars[j..j + width] == *marker && !chars[j - 1].is_whitespace())
}

/// `_` only marks italics at a word edge, so snake_case names stay intact.
fn word_edge(chars: &[char], at: usize) -> bool {
    let before = at.checked_sub(1).map(|j| chars[j]);
    let after = chars.get(at + 1).copied();
    !(before.is_some_and(char::is_alphanumeric) && after.is_some_and(char::is_alphanumeric))
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
