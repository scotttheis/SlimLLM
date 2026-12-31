//! The gestures the Assistant tab's character can make, and which one a reply calls for.

/// As saved and as MCP names them. The same names `slimllm-avatar` moves by.
pub const NAMES: [&str; 8] = [
    "wave",
    "nod",
    "shake",
    "shrug",
    "think",
    "point",
    "bow",
    "arms-crossed",
];

/// As the app shows them, in the order of [`NAMES`].
/// Every movement: the male ones in the order of [`NAMES`], then the female ones in the
/// same order.
pub const IDS: [&str; 16] = [
    "wave",
    "nod",
    "shake",
    "shrug",
    "think",
    "point",
    "bow",
    "arms-crossed",
    "wave-f",
    "nod-f",
    "shake-f",
    "shrug-f",
    "think-f",
    "point-f",
    "bow-f",
    "arms-crossed-f",
];

/// Which of them an avatar's replies use: the switch above the list.
pub const CASTS: [&str; 3] = ["male", "female", "both"];

pub const LABELS: [&str; 8] = [
    "Wave",
    "Nod",
    "Shake head",
    "Shrug",
    "Think",
    "Point",
    "Bow",
    "Arms crossed",
];

/// Words that call for a gesture: `true` only at the start of the sentence. The first that
/// fits wins, so "absolutely not" comes before "absolutely".
const CUES: [(&str, bool, &[&str]); 8] = [
    (
        "arms-crossed",
        false,
        &[
            "i won't",
            "i will not",
            "i refuse",
            "absolutely not",
            "no way",
        ],
    ),
    (
        "shrug",
        false,
        &[
            "not sure",
            "no idea",
            "i don't know",
            "hard to say",
            "who knows",
        ],
    ),
    (
        "wave",
        true,
        &[
            "hello",
            "hi",
            "hey",
            "good morning",
            "good evening",
            "goodbye",
            "bye",
            "see you",
            "welcome back",
        ],
    ),
    (
        "bow",
        false,
        &["thank you", "thanks", "you're welcome", "my pleasure"],
    ),
    (
        "shake",
        true,
        &["no", "nope", "not quite", "unfortunately", "i'm afraid"],
    ),
    (
        "nod",
        true,
        &[
            "yes",
            "yeah",
            "yep",
            "sure",
            "of course",
            "absolutely",
            "certainly",
            "okay",
            "ok",
            "got it",
            "exactly",
            "correct",
        ],
    ),
    (
        "think",
        false,
        &["hmm", "let me think", "let's see", "good question"],
    ),
    (
        "point",
        false,
        &[
            "here's",
            "here is",
            "here are",
            "look at",
            "take a look",
            "this one",
        ],
    ),
];

/// The first sentence of a reply; `None` while it is still being written (`complete` false).
#[must_use]
pub fn first_sentence(text: &str, complete: bool) -> Option<&str> {
    let text = text.trim_start();
    let mut chars = text.char_indices().peekable();
    while let Some((at, c)) = chars.next() {
        let spaced = chars.peek().is_some_and(|(_, next)| next.is_whitespace());
        if c == '\n' || (matches!(c, '.' | '!' | '?') && spaced) {
            return Some(&text[..=at]);
        }
    }
    (complete && !text.is_empty()).then_some(text)
}

/// The words alone, in lower case with one space around each.
pub(crate) fn plain(sentence: &str) -> String {
    let plain = sentence.to_lowercase().replace('\u{2019}', "'");
    let words: Vec<&str> = plain
        .split(|c: char| !(c.is_alphanumeric() || c == '\''))
        .filter(|word| !word.is_empty())
        .collect();
    format!(" {} ", words.join(" "))
}

/// The gesture that goes with `sentence`, if any.
#[must_use]
pub fn pick(sentence: &str) -> Option<&'static str> {
    let said = plain(sentence);
    CUES.iter()
        .find(|(_, start, cues)| {
            cues.iter().any(|cue| {
                let cue = format!(" {cue} ");
                if *start {
                    said.starts_with(&cue)
                } else {
                    said.contains(&cue)
                }
            })
        })
        .map(|(name, _, _)| *name)
}

/// The moods the Assistant tab can be asked to show for a moment.
pub const MOODS: [&str; 4] = ["thinking", "answering", "finished", "error"];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reply_calls_for_a_gesture_by_its_words() {
        for (said, gesture) in [
            ("Hello there!", Some("wave")),
            ("Yes, that works.", Some("nod")),
            ("No, it does not.", Some("shake")),
            ("I\u{2019}m not sure about that.", Some("shrug")),
            ("Absolutely not.", Some("arms-crossed")),
            ("Let me think.", Some("think")),
            ("Here is the list:", Some("point")),
            ("You're welcome.", Some("bow")),
            ("Nothing changed in the history.", None),
        ] {
            assert_eq!(pick(said), gesture, "{said}");
        }
        for (name, _, _) in CUES {
            assert!(NAMES.contains(&name));
        }
    }

    #[test]
    fn the_first_sentence_waits_until_it_is_whole() {
        assert_eq!(first_sentence("Yes", false), None);
        assert_eq!(first_sentence("Version 1.5", false), None);
        assert_eq!(first_sentence("Yes. It", false), Some("Yes."));
        assert_eq!(first_sentence("Yes", true), Some("Yes"));
        assert_eq!(first_sentence("", true), None);
    }
}
