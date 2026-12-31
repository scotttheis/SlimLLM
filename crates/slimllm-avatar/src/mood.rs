//! Moods on the face: they come and go gently, and give way to a talking mouth.

use crate::lookat::LookAt;
use crate::model::Model;

/// What the character feels, as the app sees it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Neutral,
    /// Looks up.
    Thinking,
    /// Relaxed.
    Answering,
    /// Happy for a moment, then neutral by itself.
    Finished,
    /// Sad for a while, then neutral by itself.
    Error,
}

/// How a mood is shown.
struct Way {
    mood: Mood,
    /// The face, and how strong.
    face: Option<(&'static str, f32)>,
    /// Seconds to come and to go.
    fade: [f32; 2],
    /// Seconds until it goes by itself.
    lasts: f32,
}

const WAYS: [Way; 4] = [
    Way {
        mood: Mood::Thinking,
        face: None,
        fade: [0.4, 0.3],
        lasts: f32::INFINITY,
    },
    Way {
        mood: Mood::Answering,
        face: Some(("relaxed", 0.5)),
        fade: [0.6, 0.6],
        lasts: f32::INFINITY,
    },
    Way {
        mood: Mood::Finished,
        face: Some(("happy", 0.7)),
        fade: [0.35, 0.8],
        lasts: 2.0,
    },
    Way {
        mood: Mood::Error,
        face: Some(("sad", 0.7)),
        fade: [0.5, 1.5],
        lasts: 5.0,
    },
];

/// A mood that is in the mouth's way is gone this soon when talking starts...
const YIELD: f32 = 0.12;
/// ...and comes back only after a silence this long, not between two sentences.
const SILENCE: f32 = 0.8;
const RETURN: f32 = 0.5;
/// Thinking eyes go this much of the way up, but bones no further than so many degrees.
const UP: f32 = 0.8;
const UP_MOST: f32 = 18.0;
/// A thinking face, where the file has the shapes: one brow down, the other up, lips pressed.
/// The last value tells whether the shape is the mouth's.
const PONDER: [(&str, f32, bool); 8] = [
    ("browDownLeft", 0.75, false),
    ("browInnerUp", 0.35, false),
    ("browOuterUpRight", 0.9, false),
    ("eyeSquintLeft", 0.45, false),
    ("mouthPressLeft", 0.5, true),
    ("mouthPressRight", 0.5, true),
    ("mouthPucker", 0.3, true),
    ("mouthLeft", 0.45, true),
];
/// The thinking head: degrees down, to its left and tipping to its right.
const HEAD: [f32; 3] = [-9.0, 13.0, 9.0];
/// They wander off sideways: how far (part of the way), and how fast.
const WANDER: f32 = 0.55;
const WANDER_PACE: f32 = 0.8;

fn smooth(level: f32) -> f32 {
    level * level * (3.0 - 2.0 * level)
}

/// The moods on the face now, from one moment to the next.
#[derive(Clone, Debug, Default)]
pub(crate) struct Moods {
    now: Mood,
    /// Seconds since `now` was asked for.
    since: f32,
    /// How far each of `WAYS` has come.
    levels: [f32; WAYS.len()],
    /// How far moods make way for the mouth.
    yielded: f32,
    /// Seconds since it last talked.
    silent: f32,
}

impl Moods {
    /// Asking again for the same mood changes nothing: a moment's mood does not start over.
    pub fn set(&mut self, mood: Mood) {
        if mood != self.now {
            self.now = mood;
            self.since = 0.0;
        }
    }

    /// How far the face makes way for a talking mouth, from 0 to 1.
    pub fn yielded(&self) -> f32 {
        self.yielded
    }

    /// Whether anything of a mood can be seen.
    pub fn shows(&self) -> bool {
        self.levels.iter().any(|level| *level > 0.0)
    }

    /// Off the face at once. One that lasts comes back with the next steps, one of a moment
    /// does not.
    pub fn clear(&mut self) {
        self.levels = Default::default();
        if WAYS
            .iter()
            .any(|w| w.mood == self.now && w.lasts.is_finite())
        {
            self.since = f32::INFINITY;
        }
    }

    /// Moves on. With `blinking`, a face that has not begun waits, so it does not cut off
    /// the blink.
    pub fn step(&mut self, seconds: f32, talking: bool, blinking: bool) {
        self.since += seconds;
        for (way, level) in WAYS.iter().zip(&mut self.levels) {
            if way.mood == self.now && self.since < way.lasts {
                if *level > 0.0 || !blinking || way.face.is_none() {
                    *level = (*level + seconds / way.fade[0]).min(1.0);
                }
            } else {
                *level = (*level - seconds / way.fade[1]).max(0.0);
            }
        }
        self.silent = if talking { 0.0 } else { self.silent + seconds };
        if talking {
            self.yielded = (self.yielded + seconds / YIELD).min(1.0);
        } else if self.silent > SILENCE {
            self.yielded = (self.yielded - seconds / RETURN).max(0.0);
        }
    }

    /// The faces of the moods, as far as `model` has them.
    pub fn faces(&self, model: &Model) -> Vec<(String, f32)> {
        let mut faces = Vec::new();
        for (way, level) in WAYS.iter().zip(self.levels) {
            let Some((name, peak)) = way.face else {
                // Files without eye bones may still have a face for looking up.
                let eyes = ["leftEye", "rightEye"];
                let bones = eyes.iter().any(|eye| model.bones.contains_key(*eye));
                let face = !model.look_at.by_face && !bones;
                if level > 0.0 && face && model.expression("lookUp").is_some() {
                    faces.push(("lookUp".to_owned(), UP * smooth(level)));
                }
                for (name, peak, mouth) in PONDER {
                    let room = if mouth { 1.0 - self.yielded } else { 1.0 };
                    let strength = peak * smooth(level) * room;
                    if strength > 0.002 && model.expression(name).is_some() {
                        faces.push((name.to_owned(), strength));
                    }
                }
                continue;
            };
            let Some(face) = model.expression(name).filter(|_| level > 0.0) else {
                continue;
            };
            let mut strength = smooth(level) * (1.0 - self.yielded * face.mouth.most());
            if way.lasts.is_infinite() {
                // Nobody goes minutes without blinking.
                strength *= 1.0 - face.blink.most();
            }
            if !face.binary {
                strength *= peak;
            }
            if strength > 0.002 {
                faces.push((name.to_owned(), strength));
            }
        }
        faces
    }

    /// How the head is held, in degrees down, to its left and tipping to its right.
    pub fn head(&self) -> [f32; 3] {
        let level = smooth(self.levels[0]);
        // It weighs one thing, then the other.
        let other = 1.0 + 0.35 * (self.since * 0.9).sin();
        [
            HEAD[0] * level,
            HEAD[1] * level * other,
            HEAD[2] * level * other,
        ]
    }

    /// Where the eyes look instead of `gaze` (degrees to its left and down).
    pub fn gaze(&self, look: &LookAt, gaze: [f32; 2]) -> [f32; 2] {
        let level = smooth(self.levels[0]);
        if level == 0.0 {
            return gaze;
        }
        let part = if look.by_face {
            UP
        } else {
            UP.min(UP_MOST / look.up.turn.max(0.001))
        };
        // Mostly to the side the head is turned to.
        let side = WANDER * (0.6 + 0.4 * (self.since * WANDER_PACE).sin());
        let up = [side * look.outer.most, -part * look.up.most];
        [0, 1].map(|i| gaze[i] + (up[i] - gaze[i]) * level)
    }
}
