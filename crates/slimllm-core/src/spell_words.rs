//! Finding the words of a text that are worth checking (prose, not code or links).

/// Byte ranges of the words that should be checked (see the module notes for what is skipped).
pub(super) fn checkable_words(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (start, end) in prose_ranges(text) {
        for (piece_start, piece_end) in non_space_runs(text, start, end) {
            let piece = &text[piece_start..piece_end];
            if skip_piece(piece) {
                continue;
            }
            for (s, e) in letter_runs(piece) {
                let word = &piece[s..e];
                let has_inner_capital = word.chars().skip(1).any(char::is_uppercase);
                if word.chars().filter(|c| c.is_alphabetic()).count() >= 2 && !has_inner_capital {
                    out.push((piece_start + s, piece_start + e));
                }
            }
        }
    }
    out
}

/// Byte ranges of the runs of non-whitespace inside `text[start..end]`.
pub(super) fn non_space_runs(text: &str, start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut run: Option<usize> = None;
    for (i, c) in text[start..end].char_indices() {
        if c.is_whitespace() {
            if let Some(s) = run.take() {
                out.push((start + s, start + i));
            }
        } else {
            run.get_or_insert(i);
        }
    }
    if let Some(s) = run {
        out.push((start + s, end));
    }
    out
}

/// Parts of `text` outside backtick code (``` fences and `inline` spans; a span ends at the
/// line's end if its closing backtick is missing).
pub(super) fn prose_ranges(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let (mut fence, mut inline, mut start) = (false, false, 0);
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'`' => {
                let run = bytes[i..].iter().take_while(|b| **b == b'`').count();
                let was_prose = !fence && !inline;
                if run >= 3 {
                    fence = !fence;
                    inline = false;
                } else if !fence {
                    inline = !inline;
                }
                if was_prose {
                    out.push((start, i));
                }
                i += run;
                if !fence && !inline {
                    start = i;
                }
                continue;
            }
            b'\n' if inline => {
                inline = false;
                start = i;
            }
            _ => {}
        }
        i += 1;
    }
    if !fence && !inline {
        out.push((start, text.len()));
    }
    out
}

/// Pieces that look like code, paths, links, emails, numbers or file names.
pub(super) fn skip_piece(piece: &str) -> bool {
    let chars: Vec<char> = piece.chars().collect();
    let symbol = chars
        .iter()
        .any(|c| c.is_ascii_digit() || "@/\\_<>={}#$%&*|~^[]+".contains(*c));
    let inner_dot = chars
        .windows(3)
        .any(|w| w[1] == '.' && w[0].is_alphanumeric() && w[2].is_alphanumeric());
    symbol || inner_dot || piece.to_lowercase().starts_with("www.")
}

/// Runs of letters inside one piece, keeping inner apostrophes ("don't", "model's").
pub(super) fn letter_runs(piece: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut run: Option<usize> = None;
    let chars: Vec<(usize, char)> = piece.char_indices().collect();
    for (k, &(i, c)) in chars.iter().enumerate() {
        let apostrophe_inside = (c == '\'' || c == '’')
            && run.is_some()
            && chars
                .get(k + 1)
                .is_some_and(|(_, next)| next.is_alphabetic());
        if c.is_alphabetic() || apostrophe_inside {
            run.get_or_insert(i);
        } else if let Some(s) = run.take() {
            out.push((s, i));
        }
    }
    if let Some(s) = run {
        out.push((s, piece.len()));
    }
    out
}
