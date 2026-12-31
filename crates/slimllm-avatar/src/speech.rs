//! A mouth that follows spoken words. Neighbouring sounds run into each other the way they do
//! for people (after JALI, SIGGRAPH 2016): the lips always meet for M, B and P and the lower
//! lip touches the teeth for F and V, rounded lips start early, and sounds made with the
//! tongue leave the lips to their neighbours. See docs/LIP_SYNC.md.

use crate::model::Model;

/// One sound of the speech, in seconds from now (what was heard already is below zero).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    /// As the CMU word list writes it: `AA`, `M`, `SH`.
    pub sound: &'static str,
    pub start: f32,
    pub end: f32,
    /// From 0 to 1.
    pub loud: f32,
}

impl Cue {
    /// A sound that goes on and on, for a picture; `None` for one there is not.
    #[must_use]
    pub fn held(sound: &str) -> Option<Self> {
        let sound = KNOWN.into_iter().find(|known| *known == sound)?;
        Some(Self {
            sound,
            start: -1.0,
            end: 1.0,
            loud: 0.85,
        })
    }
}

/// Every sound of English.
pub const KNOWN: [&str; 39] = [
    "AA", "AE", "AH", "AO", "AW", "AY", "B", "CH", "D", "DH", "EH", "ER", "EY", "F", "G", "HH",
    "IH", "IY", "JH", "K", "L", "M", "N", "NG", "OW", "OY", "P", "R", "S", "SH", "T", "TH", "UH",
    "UW", "V", "W", "Y", "Z", "ZH",
];

/// People see a mouth move before they hear it; a picture also needs time to be shown.
const LEAD: f32 = 0.08;
/// A mouth gets ready for a sound, and relaxes after it, in this many seconds.
const REACH: f32 = 0.12;
/// For sounds that need the lips most.
const FAR_REACH: f32 = 0.17;
/// Lips meet and part in this many seconds.
const SNAP: f32 = 0.07;
/// Lips that meet stay so at least this long, or no picture would show it.
const MEET: f32 = 0.06;
/// How hard a mouth pulls back to rest.
const REST: f32 = 0.12;

/// What the parts of a mouth do; 0 is at rest, 1 as far as talking goes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mouth {
    pub jaw: f32,
    /// Lips pushed forward, as in "you".
    pub round: f32,
    /// Lips forward and open, as in "she".
    pub funnel: f32,
    /// Corners apart, as in "see".
    pub wide: f32,
    /// Teeth showing, as in "see".
    pub teeth: f32,
    /// Lips together, as in "me".
    pub press: f32,
    /// Lower lip against the upper teeth, as in "fee".
    pub tuck: f32,
}

/// How a sound is made.
struct Shape {
    jaw: f32,
    /// Round, funnel, wide, teeth.
    lips: [f32; 4],
    /// How much the sound insists on its jaw, and on its lips.
    holds: [f32; 2],
    reach: f32,
}

const fn vowel(jaw: f32, lips: [f32; 4]) -> Shape {
    Shape {
        jaw,
        lips,
        holds: [1.0, 1.0],
        reach: REACH,
    }
}

const fn lips(jaw: f32, lips: [f32; 4]) -> Shape {
    Shape {
        jaw,
        lips,
        holds: [0.8, 2.0],
        reach: FAR_REACH,
    }
}

/// Made with the tongue: the lips do as their neighbours do.
const fn tongue(jaw: f32) -> Shape {
    Shape {
        jaw,
        lips: [0.0, 0.0, 0.0, 0.15],
        holds: [0.5, 0.1],
        reach: REACH,
    }
}

fn shape(sound: &str) -> Shape {
    match sound {
        "AA" => vowel(1.0, [0.0, 0.0, 0.0, 0.1]),
        "AE" => vowel(0.8, [0.0, 0.0, 0.4, 0.3]),
        "AH" => vowel(0.55, [0.0, 0.0, 0.1, 0.1]),
        "AO" => vowel(0.75, [0.15, 0.6, 0.0, 0.0]),
        "EH" => vowel(0.6, [0.0, 0.0, 0.4, 0.25]),
        "ER" => vowel(0.35, [0.35, 0.35, 0.0, 0.1]),
        "IH" => vowel(0.4, [0.0, 0.0, 0.4, 0.3]),
        "IY" => vowel(0.25, [0.0, 0.0, 0.85, 0.5]),
        "UH" => vowel(0.4, [0.45, 0.3, 0.0, 0.0]),
        "UW" => lips(0.25, [1.0, 0.1, 0.0, 0.0]),
        "W" => lips(0.12, [1.0, 0.0, 0.0, 0.0]),
        "R" => vowel(0.25, [0.4, 0.3, 0.0, 0.1]),
        "Y" => vowel(0.2, [0.0, 0.0, 0.6, 0.3]),
        "SH" | "ZH" | "CH" | "JH" => lips(0.12, [0.15, 0.8, 0.0, 0.45]),
        // The teeth nearly close to hiss.
        "S" | "Z" => Shape {
            jaw: 0.08,
            lips: [0.0, 0.0, 0.35, 0.55],
            holds: [1.6, 0.5],
            reach: REACH,
        },
        "M" | "B" | "P" => Shape {
            jaw: 0.1,
            lips: [0.0; 4],
            holds: [0.8, 0.15],
            reach: REACH,
        },
        "F" | "V" => Shape {
            jaw: 0.12,
            lips: [0.0, 0.0, 0.1, 0.2],
            holds: [1.0, 0.5],
            reach: REACH,
        },
        "TH" | "DH" => tongue(0.3),
        "T" | "D" | "N" | "L" => tongue(0.25),
        "K" | "G" | "NG" => tongue(0.3),
        // HH is only breath.
        _ => Shape {
            jaw: 0.3,
            lips: [0.0; 4],
            holds: [0.1, 0.0],
            reach: REACH,
        },
    }
}

/// Vowels that are two sounds, one after the other.
fn halves(sound: &'static str) -> [&'static str; 2] {
    match sound {
        "AW" => ["AA", "UH"],
        "AY" => ["AA", "IH"],
        "EY" => ["EH", "IY"],
        "OW" => ["AO", "UW"],
        "OY" => ["AO", "IY"],
        one => [one, one],
    }
}

/// How far zero is from the time between `start` and `end`.
fn distance(start: f32, end: f32) -> f32 {
    start.max(-end).max(0.0)
}

/// From 1 at 0 to 0 at `reach`, without a kink.
fn ease(distance: f32, reach: f32) -> f32 {
    let near = (1.0 - distance / reach).clamp(0.0, 1.0);
    near * near * (3.0 - 2.0 * near)
}

impl Mouth {
    /// The mouth for the sounds around now.
    #[must_use]
    pub fn now(cues: &[Cue]) -> Self {
        let mut mouth = Self::default();
        let (mut jaw, mut jaws) = (0.0, REST);
        let (mut lips, mut hold) = ([0.0; 4], REST);
        for cue in cues {
            let (start, end) = (cue.start - LEAD, cue.end - LEAD);
            let [first, second] = halves(cue.sound);
            let middle = if first == second {
                end
            } else {
                start + 0.55 * (end - start)
            };
            for (sound, start, end) in [(first, start, middle), (second, middle, end)] {
                if start >= end {
                    continue;
                }
                let shape = shape(sound);
                let near = ease(distance(start, end), shape.reach);
                // Louder is wider open.
                jaw += shape.holds[0] * near * shape.jaw * (0.5 + 0.6 * cue.loud);
                jaws += shape.holds[0] * near;
                for (sum, part) in lips.iter_mut().zip(shape.lips) {
                    *sum += shape.holds[1] * near * part;
                }
                hold += shape.holds[1] * near;
            }
            let more = (MEET - (end - start)).max(0.0) / 2.0;
            let meet = ease(distance(start - more, end + more), SNAP);
            match cue.sound {
                "M" | "B" | "P" => mouth.press = mouth.press.max(meet),
                "F" | "V" => mouth.tuck = mouth.tuck.max(meet),
                _ => {}
            }
        }
        mouth.tuck *= 1.0 - mouth.press;
        let open = 1.0 - mouth.press;
        mouth.jaw = (jaw / jaws).min(1.0) * (1.0 - 0.8 * mouth.press) * (1.0 - 0.7 * mouth.tuck);
        let [round, funnel, wide, teeth] = lips.map(|part| part / hold);
        mouth.round = round;
        mouth.funnel = funnel * (1.0 - 0.7 * mouth.press) * (1.0 - 0.7 * mouth.tuck);
        mouth.wide = wide;
        mouth.teeth = teeth * open;
        mouth
    }

    /// The faces of `model` that make this mouth. Files with the detailed mouth shapes of
    /// face tracking use those; the others mix their five vowels.
    #[must_use]
    pub fn faces(&self, model: &Model) -> Vec<(String, f32)> {
        let detailed = ["jawOpen", "mouthClose", "mouthFunnel", "mouthPucker"];
        let found = if detailed.iter().all(|name| model.expression(name).is_some()) {
            self.detailed()
        } else {
            self.vowels()
        };
        found
            .into_iter()
            .filter(|(_, strength)| *strength > 0.002)
            .map(|(name, strength)| (name.to_owned(), strength.min(1.0)))
            .collect()
    }

    fn detailed(&self) -> Vec<(&'static str, f32)> {
        let jaw = 0.55 * self.jaw;
        let mut faces = vec![
            ("jawOpen", jaw),
            // It undoes what the jaw opens.
            ("mouthClose", jaw * self.press),
            ("mouthPucker", 0.9 * self.round),
            ("mouthFunnel", 0.75 * self.funnel),
            ("mouthRollLower", 0.8 * self.tuck + 0.2 * self.press),
            ("mouthRollUpper", 0.2 * self.press),
        ];
        for (left, right, strength) in [
            ("mouthPressLeft", "mouthPressRight", 0.5 * self.press),
            ("mouthStretchLeft", "mouthStretchRight", 0.4 * self.wide),
            ("mouthSmileLeft", "mouthSmileRight", 0.25 * self.wide),
            (
                "mouthUpperUpLeft",
                "mouthUpperUpRight",
                0.4 * self.teeth + 0.35 * self.tuck,
            ),
            (
                "mouthLowerDownLeft",
                "mouthLowerDownRight",
                0.5 * self.teeth,
            ),
        ] {
            faces.extend([(left, strength), (right, strength)]);
        }
        faces
    }

    fn vowels(&self) -> Vec<(&'static str, f32)> {
        // There is no face for closed lips: they close when nothing else is there.
        let open = (1.0 - self.press) * (1.0 - 0.8 * self.tuck);
        let round = self.round * (1.0 - 0.6 * self.press);
        let oh = self.funnel * open;
        let ee = 0.45 * self.wide * open;
        let ih = 0.4 * self.teeth * open + 0.25 * self.tuck;
        let left = (1.0 - round - oh - ee).max(0.0);
        vec![
            ("aa", 0.8 * self.jaw * left * (1.0 - self.press)),
            ("ou", 0.8 * round),
            ("oh", oh),
            ("ee", ee),
            ("ih", ih * (1.0 - round)),
        ]
    }
}

#[cfg(test)]
#[path = "speech_tests.rs"]
mod tests;
