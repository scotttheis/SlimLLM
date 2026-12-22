//! Picture size rules (the image design notes "Sizes"): sides are multiples of 32, 256 to 2048.

use crate::api::Size;
use crate::error::{ImageError, Result};
use crate::shape;

const MIN_SIDE: u32 = 256;
const MAX_SIDE: u32 = 2048;
const MEGAPIXEL: f64 = 1_048_576.0;

const SQUARE: Size = Size {
    width: 1024,
    height: 1024,
};
const WIDE: Size = Size {
    width: 1344,
    height: 768,
};
const TALL: Size = Size {
    width: 768,
    height: 1344,
};

/// What an edit starts from when the person gave no size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EditBase {
    /// A SlimLLM result: keeps its own size.
    Result(Size),
    /// An attached picture: keeps its shape at about one megapixel.
    Attached { w: u32, h: u32 },
}

/// Nearest multiple of 32, clamped to 256..=2048.
pub fn round32(v: u32) -> u32 {
    let rounded = (u64::from(v) + 16) / 32 * 32;
    let clamped = rounded.clamp(u64::from(MIN_SIDE), u64::from(MAX_SIDE));
    u32::try_from(clamped).unwrap_or(MAX_SIDE)
}

fn round_size(s: Size) -> Size {
    Size {
        width: round32(s.width),
        height: round32(s.height),
    }
}

/// Both sides or neither.
pub fn check_given(w: Option<u32>, h: Option<u32>) -> Result<Option<Size>> {
    match (w, h) {
        (Some(width), Some(height)) => Ok(Some(Size { width, height })),
        (None, None) => Ok(None),
        _ => Err(ImageError::BadRequest(
            "Give both width and height, or neither.".into(),
        )),
    }
}

/// An explicit `<w>x<h>` (spaces allowed around the x) with both sides in 256..=2048.
fn explicit_size(text: &str) -> Option<Size> {
    let b = text.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        let first = &text[start..i];
        let mut j = i;
        while j < b.len() && b[j] == b' ' {
            j += 1;
        }
        if j < b.len() && b[j] == b'x' {
            j += 1;
            while j < b.len() && b[j] == b' ' {
                j += 1;
            }
            let s2 = j;
            while j < b.len() && b[j].is_ascii_digit() {
                j += 1;
            }
            if j > s2 {
                let ok = |v: u32| (MIN_SIDE..=MAX_SIDE).contains(&v);
                if let (Ok(width), Ok(height)) = (first.parse::<u32>(), text[s2..j].parse::<u32>())
                    && ok(width)
                    && ok(height)
                {
                    return Some(round_size(Size { width, height }));
                }
            }
        }
    }
    None
}

fn word_size(text: &str) -> Option<Size> {
    let tokens: Vec<&str> = text
        .split(|c: char| !c.is_alphanumeric() && c != ':')
        .map(|t| t.trim_matches(':'))
        .filter(|t| !t.is_empty())
        .collect();
    for (i, t) in tokens.iter().enumerate() {
        let next = tokens.get(i + 1).copied().unwrap_or("");
        let picture = matches!(next, "photo" | "image" | "picture");
        let format = matches!(next, "format" | "orientation");
        match *t {
            "16:9" | "widescreen" | "panorama" => return Some(WIDE),
            "wide" if picture || next == "shot" => return Some(WIDE),
            "landscape" if format => return Some(WIDE),
            "9:16" => return Some(TALL),
            "tall" | "vertical" if picture => return Some(TALL),
            "portrait" if format => return Some(TALL),
            _ => {}
        }
    }
    None
}

/// The size the prompt's own words ask for, if any.
pub fn size_from_words(prompt: &str) -> Option<Size> {
    let lower = prompt.to_lowercase();
    explicit_size(&lower).or_else(|| word_size(&lower))
}

/// A new picture: given size, else the prompt's words, else the shape that suits what it
/// describes, else 1024x1024.
pub fn new_size(given: Option<Size>, prompt: &str) -> Size {
    match given {
        Some(s) => round_size(s),
        None => size_from_words(prompt)
            .or_else(|| shape::suited(prompt))
            .unwrap_or(SQUARE),
    }
}

/// An edit: given size, else the prompt's words, else the shape that suits what it
/// describes, else what the base keeps.
pub fn edit_size(given: Option<Size>, prompt: &str, base: EditBase) -> Size {
    if let Some(s) = given {
        return round_size(s);
    }
    if let Some(s) = size_from_words(prompt) {
        return s;
    }
    if !shape::keeps_shape(prompt)
        && let Some(s) = shape::suited(prompt)
    {
        return s;
    }
    match base {
        EditBase::Result(s) => round_size(s),
        EditBase::Attached { w, h } => {
            let area = f64::from(w.max(1)) * f64::from(h.max(1));
            let scale = (MEGAPIXEL / area).sqrt();
            let side = |v: u32| (f64::from(v) * scale).round().clamp(0.0, 1.0e6) as u32;
            Size {
                width: round32(side(w)),
                height: round32(side(h)),
            }
        }
    }
}
