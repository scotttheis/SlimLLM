//! Moods the character can act out: a face, often with a tilt of the head or a pose. They are
//! in `moods.json`, written for characters with the 52 face-tracking shapes; others get the
//! nearest of the plain faces every file has.

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;

use crate::gesture::Gesture;
use crate::model::Model;
use crate::order::{Clip, Motion, Step, bone};
use crate::place::{self, Holds};
use crate::{Error, Result};

pub const FEELINGS: [&str; 67] = [
    "happy",
    "excited",
    "relaxed",
    "sleepy",
    "curious",
    "confused",
    "surprised",
    "shy",
    "embarrassed",
    "thoughtful",
    "laughing",
    "crying",
    "cheering",
    "calm",
    "focused",
    "proud",
    "smug",
    "sarcastic",
    "unimpressed",
    "sad",
    "angry",
    "fake-innocence",
    "fake-apology",
    "jealous",
    "outraged",
    "i-know",
    "awkward-grin",
    "forced-smile",
    "sulking",
    "dead-grin",
    "staring",
    "villain-glee",
    "mood-glitch",
    "smile-crying",
    "not-plotting",
    "fan-mode",
    "frozen-smile",
    "confident",
    "wink",
    "raised-eyebrow",
    "eye-contact",
    "half-smile",
    "amused",
    "gentle-smile",
    "knowing-look",
    "hand-to-chest",
    "poised",
    "sultry-wink",
    "pouting-lips",
    "blow-kiss",
    "lip-bite",
    "bedroom-eyes",
    "hair-twirl",
    "tongue-poke",
    "shy-blush",
    "smirk",
    "neck-tilt",
    "over-shoulder",
    "embrace",
    "confident-sway",
    "breathless",
    "hungry",
    "blushing",
    "bliss-closed",
    "bliss-open",
    "pouting",
    "flushed",
];

/// The corners of a mouth go apart no further than this.
const WIDEST: f32 = 1.0;

type Faces = BTreeMap<String, f32>;

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Feeling {
    /// For files without the face-tracking shapes.
    plain: Faces,
    /// The movement of this ready-made motion, with `faces` and `bones` in place of its own.
    like: Option<String>,
    /// Made along with it.
    gesture: Option<String>,
    faces: Faces,
    bones: BTreeMap<String, [f32; 3]>,
    /// A face without a side, such as `mouthSmile`, is both sides.
    steps: Vec<Step>,
}

/// Whether the character has the face-tracking shapes.
fn detailed(model: &Model) -> bool {
    model.expression("mouthSmileLeft").is_some() && model.expression("browInnerUp").is_some()
}

/// The faces as this character has them.
fn known(model: &Model, faces: Faces) -> Faces {
    let mut found = Faces::new();
    // One side by name counts more than both sides together.
    let (sided, both): (Vec<_>, Vec<_>) = faces
        .into_iter()
        .partition(|(name, _)| model.face(name).is_some());
    for (name, strength) in both {
        for side in ["Left", "Right"] {
            let name = format!("{name}{side}");
            if model.face(&name).is_some() {
                found.insert(name, strength);
            }
        }
        if name == "jawOpen" && model.face("aa").is_some() {
            found.insert("aa".into(), strength);
        }
    }
    found.extend(sided);
    // These both pull the corners of the mouth apart: together no further than one of them.
    for side in ["Left", "Right"] {
        let wide = ["mouthSmile", "mouthStretch"].map(|name| format!("{name}{side}"));
        let sum: f32 = wide.iter().filter_map(|name| found.get(name)).sum();
        for name in wide.iter().filter(|_| sum > WIDEST) {
            if let Some(strength) = found.get_mut(name) {
                *strength *= WIDEST / sum;
            }
        }
    }
    found
}

/// One of [`FEELINGS`] for this character. `motion` gives a ready-made motion fitted to it.
pub fn feeling(
    model: &Model,
    name: &str,
    motion: impl Fn(&str) -> Result<(Motion, Holds)>,
) -> Result<(Clip, Holds)> {
    let wrong = |error: serde_json::Error| Error::new(error.to_string());
    let mut all: BTreeMap<String, Value> =
        serde_json::from_str(include_str!("moods.json")).map_err(wrong)?;
    let mut feeling = all
        .remove(name)
        .ok_or_else(|| Error::new(format!("no mood named '{name}'")))?;
    let holds = place::take(&mut feeling)?;
    let feeling: Feeling = serde_json::from_value(feeling).map_err(wrong)?;
    let (mut acted, holds) = match &feeling.like {
        Some(like) => motion(like)?,
        None => (
            Motion {
                steps: feeling.steps,
                ..Motion::default()
            },
            holds,
        ),
    };
    for step in &mut acted.steps {
        if !feeling.faces.is_empty() {
            step.faces.clone_from(&feeling.faces);
        }
        step.bones.extend(feeling.bones.clone());
        step.bones.retain(|name, _| bone(model, name).is_some());
        step.faces = known(model, std::mem::take(&mut step.faces));
    }
    // What one step shows is gone in the next, unless that says it too.
    let used = acted.steps.iter().flat_map(|step| step.faces.keys());
    let used: BTreeSet<String> = used.cloned().collect();
    for step in &mut acted.steps {
        for name in &used {
            step.faces.entry(name.clone()).or_insert(0.0);
        }
    }
    if !detailed(model)
        && let Some(first) = acted.steps.first_mut()
    {
        let plain = feeling.plain.into_iter();
        first
            .faces
            .extend(plain.filter(|(name, _)| model.face(name).is_some()));
    }
    let mut clip = acted.clip(model)?;
    clip.gesture = feeling.gesture.as_deref().and_then(Gesture::from_name);
    clip.gives_way = true;
    Ok((clip, holds))
}
