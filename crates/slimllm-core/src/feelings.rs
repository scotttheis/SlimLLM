//! The moods the Assistant tab's character can act out: their names, their buttons, and how a
//! reply calls for one. The movements themselves are in `slimllm-avatar`.

/// A name and its button.
pub type Feeling = (&'static str, &'static str);

pub const EVERYDAY: [Feeling; 21] = [
    ("happy", "Happy"),
    ("excited", "Excited"),
    ("relaxed", "Relaxed"),
    ("sleepy", "Sleepy"),
    ("curious", "Curious"),
    ("confused", "Confused"),
    ("surprised", "Surprised"),
    ("shy", "Shy"),
    ("embarrassed", "Embarrassed"),
    ("thoughtful", "Thoughtful"),
    ("laughing", "Laughing"),
    ("crying", "Crying"),
    ("cheering", "Cheering"),
    ("calm", "Calm"),
    ("focused", "Focused"),
    ("proud", "Proud"),
    ("smug", "Smug"),
    ("sarcastic", "Sarcastic"),
    ("unimpressed", "Unimpressed"),
    ("sad", "Sad"),
    ("angry", "Angry"),
];
pub const COMEDY: [Feeling; 16] = [
    ("fake-innocence", "Fake innocence"),
    ("fake-apology", "Fake apology"),
    ("jealous", "Drama jealous"),
    ("outraged", "Mock outrage"),
    ("i-know", "I know..."),
    ("awkward-grin", "Awkward grin"),
    ("forced-smile", "Forced smile"),
    ("sulking", "Big sulk"),
    ("dead-grin", "Dead-eyed grin"),
    ("staring", "Intense stare"),
    ("villain-glee", "Villain glee"),
    ("mood-glitch", "Mood glitch"),
    ("smile-crying", "Smile-crying"),
    ("not-plotting", "Not plotting"),
    ("fan-mode", "Fan mode"),
    ("frozen-smile", "Frozen smile"),
];
pub const WARM: [Feeling; 10] = [
    ("confident", "Confident"),
    ("wink", "Playful wink"),
    ("raised-eyebrow", "Raised brow"),
    ("eye-contact", "Eye contact"),
    ("half-smile", "Half-smile"),
    ("amused", "Amused"),
    ("gentle-smile", "Gentle smile"),
    ("knowing-look", "Knowing look"),
    ("hand-to-chest", "Hand to chest"),
    ("poised", "Poised"),
];
pub const FLIRTY: [Feeling; 13] = [
    ("sultry-wink", "Sultry wink"),
    ("pouting-lips", "Pouting lips"),
    ("blow-kiss", "Blow a kiss"),
    ("lip-bite", "Bite lip"),
    ("bedroom-eyes", "Bedroom eyes"),
    ("hair-twirl", "Hair twirl"),
    ("tongue-poke", "Tongue poke"),
    ("shy-blush", "Shy blush"),
    ("smirk", "Smirk"),
    ("neck-tilt", "Neck tilt"),
    ("over-shoulder", "Over shoulder"),
    ("embrace", "Welcome hug"),
    ("confident-sway", "Sway"),
];
pub const REACTIONS: [Feeling; 7] = [
    ("breathless", "Out of breath"),
    ("hungry", "Hungry"),
    ("blushing", "Blushing"),
    ("bliss-closed", "Bliss (closed)"),
    ("bliss-open", "Bliss (open)"),
    ("pouting", "Pouting"),
    ("flushed", "Flushed"),
];

/// The groups, as the panel shows them.
pub const GROUPS: [(&str, &[Feeling]); 5] = [
    ("Everyday", &EVERYDAY),
    ("Reactions", &REACTIONS),
    ("Warm", &WARM),
    ("Comedy", &COMEDY),
    ("Flirty", &FLIRTY),
];

/// Hands and poses that fit a conversation, besides `gestures::NAMES`.
const MOVES: [&str; 12] = [
    "clap",
    "thumbs-up",
    "thumbs-down",
    "facepalm",
    "eye-roll",
    "heart-hands",
    "air-quotes",
    "finger-guns",
    "you-thought",
    "slow-clap",
    "finger-wag",
    "bonk",
];

/// What a model says when it means one of ours.
const ALSO: [(&str, &str); 26] = [
    ("smile", "happy"),
    ("smiling", "happy"),
    ("joy", "happy"),
    ("grin", "happy"),
    ("laugh", "laughing"),
    ("giggle", "laughing"),
    ("chuckle", "amused"),
    ("sorry", "sad"),
    ("sympathetic", "sad"),
    ("concerned", "sad"),
    ("worried", "sad"),
    ("cry", "crying"),
    ("shocked", "surprised"),
    ("amazed", "surprised"),
    ("annoyed", "unimpressed"),
    ("mad", "angry"),
    ("tired", "sleepy"),
    ("thinking", "thoughtful"),
    ("interested", "curious"),
    ("neutral", "calm"),
    ("blush", "blushing"),
    ("pout", "pouting"),
    ("playful", "wink"),
    ("bliss", "bliss-closed"),
    ("delighted", "excited"),
    ("starving", "hungry"),
];

pub fn all() -> impl Iterator<Item = Feeling> {
    GROUPS.into_iter().flat_map(|(_, group)| group).copied()
}

/// What `[words]` in a reply means: a mood, a gesture or a move.
#[must_use]
pub fn tag(words: &str) -> Option<&'static str> {
    let name = words.trim().to_lowercase().replace([' ', '_'], "-");
    let own = all().map(|(name, _)| name);
    let own = own.chain(crate::gestures::NAMES).chain(MOVES);
    own.into_iter().find(|known| *known == name).or_else(|| {
        let mut also = ALSO.iter();
        also.find(|(said, _)| *said == name).map(|(_, own)| *own)
    })
}

/// What the model that chats is told, so that its body goes along with what it says.
#[must_use]
pub fn instructions() -> String {
    let names = |group: &[Feeling]| group.iter().map(|(name, _)| *name).collect::<Vec<_>>();
    let everyday: Vec<&str> = [&EVERYDAY[..], &REACTIONS, &WARM, &COMEDY]
        .into_iter()
        .flat_map(names)
        .chain(crate::gestures::NAMES)
        .chain(MOVES)
        .collect();
    format!(
        "Your face and body show what you feel. Begin every reply with one tag in square \
         brackets that fits what the talk is about, as in: [hungry] Oh, that burger sounds \
         amazing! In a longer reply add another tag where your feeling changes. The user sees \
         the movement and never the tag, so do not mention tags. Vary them; [calm] or \
         [eye-contact] suit plain facts, [sad] bad news. Tags: {}. Only while the user is \
         flirting with you: {}.",
        everyday.join(", "),
        names(&FLIRTY).join(", ")
    )
}

/// For a model that writes no tags: words that call for a mood.
const CUES: [(&str, &[&str]); 10] = [
    (
        "hungry",
        &[
            "burger",
            "pizza",
            "bacon",
            "delicious",
            "yummy",
            "tasty",
            "mouth watering",
            "mouthwatering",
            "hungry",
        ],
    ),
    ("laughing", &["haha", "hahaha", "lol", "hilarious"]),
    (
        "sad",
        &["sorry to hear", "so sorry", "that's sad", "heartbreaking"],
    ),
    (
        "embarrassed",
        &["my mistake", "oops", "my bad", "i apologize"],
    ),
    ("surprised", &["wow", "whoa", "no kidding", "oh my"]),
    (
        "excited",
        &["amazing", "awesome", "can't wait", "so exciting"],
    ),
    (
        "happy",
        &[
            "glad",
            "happy to",
            "great to",
            "wonderful",
            "congratulations",
        ],
    ),
    ("confused", &["what do you mean", "i don't follow"]),
    ("curious", &["tell me more", "how about you", "interesting"]),
    ("proud", &["i did it", "all done", "nailed it"]),
];

/// The mood that goes with `sentence`, if any.
#[must_use]
pub fn pick(sentence: &str) -> Option<&'static str> {
    let said = crate::gestures::plain(sentence);
    let fits = |cue: &&str| said.contains(&format!(" {cue} "));
    let mut cues = CUES.iter();
    cues.find(|(_, cues)| cues.iter().any(&fits))
        .map(|(name, _)| *name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_and_words_lead_to_moods_there_are() {
        assert_eq!(tag("Hungry"), Some("hungry"));
        assert_eq!(tag(" fake innocence "), Some("fake-innocence"));
        assert_eq!(tag("wave"), Some("wave"));
        assert_eq!(tag("smile"), Some("happy"));
        assert_eq!(tag("1"), None);
        assert_eq!(pick("That burger sounds delicious!"), Some("hungry"));
        assert_eq!(pick("The file has 3 lines."), None);
        for name in ALSO
            .map(|(_, own)| own)
            .into_iter()
            .chain(CUES.map(|(n, _)| n))
        {
            assert!(all().any(|(known, _)| known == name), "{name}");
        }
        assert!(instructions().contains("frozen-smile"));
    }
}
