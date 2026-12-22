//! The shape that suits what a prompt describes, when it names no size or format itself:
//! tall for a standing person, wide for scenery, square for a logo. Plain word matching, so it
//! is instant and needs no model. Every shape is about one megapixel.

use crate::api::Size;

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
/// Upright, less narrow than [`TALL`]: a head and shoulders.
const UPRIGHT: Size = Size {
    width: 896,
    height: 1152,
};

/// (shape, how much the words count, the words). Words count once each.
const HINTS: &[(Size, u32, &[&str])] = &[
    (
        SQUARE,
        5,
        &[
            "logo",
            "icon",
            "avatar",
            "emblem",
            "sticker",
            "profile picture",
            "album cover",
        ],
    ),
    (
        TALL,
        4,
        &[
            "full body",
            "full length",
            "whole body",
            "head to toe",
            "head to feet",
            "phone wallpaper",
        ],
    ),
    (
        TALL,
        2,
        &[
            "standing",
            "stands",
            "stand up",
            "skyscraper",
            "waterfall",
            "lighthouse",
        ],
    ),
    (
        UPRIGHT,
        3,
        &[
            "portrait",
            "headshot",
            "selfie",
            "poster",
            "book cover",
            "magazine cover",
        ],
    ),
    (
        WIDE,
        4,
        &[
            "banner",
            "desktop wallpaper",
            "panoramic",
            "lying down",
            "group of",
            "group photo",
        ],
    ),
    (
        WIDE,
        1,
        &[
            "landscape",
            "scenery",
            "skyline",
            "cityscape",
            "seascape",
            "horizon",
            "mountains",
            "valley",
            "countryside",
            "beach",
            "crowd",
            "battle",
            "army",
            "lying",
            "wallpaper",
        ],
    ),
];

/// The words that ask for the shape to stay as it is.
const KEEP: &[&str] = &["same format", "same shape", "same size", "same aspect"];

/// The prompt as lower-case words with one space around each.
fn words(prompt: &str) -> String {
    let mut out = String::from(" ");
    for word in prompt.to_lowercase().split(|c: char| !c.is_alphanumeric()) {
        if !word.is_empty() {
            out.push_str(word);
            out.push(' ');
        }
    }
    out
}

fn says(text: &str, phrase: &str) -> bool {
    text.contains(&format!(" {phrase} "))
}

/// The prompt asks to leave the shape alone.
pub(crate) fn keeps_shape(prompt: &str) -> bool {
    let text = words(prompt);
    KEEP.iter().any(|phrase| says(&text, phrase))
}

/// The shape that suits `prompt`; None when nothing in it points one way.
pub(crate) fn suited(prompt: &str) -> Option<Size> {
    let text = words(prompt);
    let mut scores: Vec<(Size, u32)> = Vec::new();
    for (shape, weight, phrases) in HINTS {
        let found = phrases.iter().filter(|p| says(&text, p)).count();
        let score = weight * u32::try_from(found).unwrap_or(1);
        if score == 0 {
            continue;
        }
        match scores.iter_mut().find(|(s, _)| s == shape) {
            Some((_, total)) => *total += score,
            None => scores.push((*shape, score)),
        }
    }
    let best = scores.iter().map(|(_, score)| *score).max()?;
    let mut top = scores.iter().filter(|(_, score)| *score == best);
    let (shape, _) = top.next()?;
    top.next().is_none().then_some(*shape)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_subject_picks_the_shape() {
        for (prompt, shape) in [
            ("a knight, full body", Some(TALL)),
            ("make her stand up", Some(TALL)),
            ("a man standing on a beach", Some(TALL)),
            ("Portrait of a king", Some(UPRIGHT)),
            ("a mountains landscape at dawn", Some(WIDE)),
            ("a group of friends standing around", Some(WIDE)),
            ("a logo for my bakery", Some(SQUARE)),
            ("make the hat red", None),
            ("a bonfire", None),
        ] {
            assert_eq!(suited(prompt), shape, "{prompt}");
        }
        assert!(keeps_shape("show the full body, same format"));
        assert!(!keeps_shape("show the full body"));
    }
}
