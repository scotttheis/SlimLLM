//! What may be asked of a character: poses, faces and motions, with the names of its file.

use std::collections::BTreeMap;
use std::sync::Arc;

use glam::{EulerRot, Quat, Vec3};
use serde::{Deserialize, Serialize};

use crate::gesture::Gesture;
use crate::guard::Sunk;
use crate::model::Model;
use crate::shell::Shell;
use crate::{Error, Result};

/// A motion file longer than this is refused.
const MAX_STEPS: usize = 2000;
const MAX_SECONDS: f32 = 600.0;
/// Nobody walks further than this, in metres.
const FAR: f32 = 20.0;

/// One pose, and how to get there.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Step {
    /// Seconds to get there.
    pub seconds: f32,
    /// Seconds to stay before the next step.
    pub wait: f32,
    /// Bone to degrees: forward, to its left, tipping to its right; from arms straight out.
    pub bones: BTreeMap<String, [f32; 3]>,
    /// Face shape to strength, 0 to 1.
    pub faces: BTreeMap<String, f32>,
    /// Metres to its left, up and forward from where it stands.
    pub place: Option<[f32; 3]>,
    /// Degrees the whole character is turned to its left.
    pub turn: Option<f32>,
}

impl Default for Step {
    fn default() -> Self {
        Self {
            seconds: 0.5,
            wait: 0.0,
            bones: BTreeMap::new(),
            faces: BTreeMap::new(),
            place: None,
            turn: None,
        }
    }
}

/// A motion as it is written down and saved.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Motion {
    pub steps: Vec<Step>,
    /// Starts over at its end.
    pub repeat: bool,
    /// Holds the foam hammer in its right hand.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hammer: bool,
}

/// One moment of a [`Clip`].
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Key {
    pub seconds: f32,
    pub wait: f32,
    /// Starts and stops gently; not for the dense moments of a recorded motion.
    pub gentle: bool,
    /// Turned from the resting pose, along the room's axes with the character facing the
    /// viewer.
    pub bones: Vec<(String, Quat)>,
    pub faces: Vec<(String, f32)>,
    pub place: Option<Vec3>,
    /// Radians.
    pub turn: Option<f32>,
}

/// A motion ready to play.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub(crate) keys: Vec<Key>,
    pub repeat: bool,
    /// Stays in its last pose instead of going back to standing.
    pub hold: bool,
    pub hammer: bool,
    /// Its mouth leaves room for talking.
    pub gives_way: bool,
    /// Stops at every step, also where it could go on.
    pub(crate) halts: bool,
    /// The body and clothes its arms stay out of.
    pub(crate) shell: Option<Arc<Shell>>,
    /// How deep in it the hands and forearms may be, left and right.
    pub(crate) sunk: [Sunk; 2],
    /// Made at the same time.
    pub gesture: Option<Gesture>,
}

pub(crate) fn quat([forward, left, right]: [f32; 3]) -> Quat {
    let [x, y, z] = [forward, left, right].map(f32::to_radians);
    Quat::from_euler(EulerRot::YXZ, y, x, z)
}

impl From<&Step> for Key {
    fn from(step: &Step) -> Self {
        let bones = step.bones.iter();
        let faces = step.faces.iter();
        Self {
            seconds: step.seconds,
            wait: step.wait,
            gentle: true,
            bones: bones.map(|(n, turn)| (n.clone(), quat(*turn))).collect(),
            faces: faces.map(|(n, s)| (n.clone(), *s)).collect(),
            place: step.place.map(Vec3::from_array),
            turn: step.turn.map(f32::to_radians),
        }
    }
}

/// `names`, with those most like `wanted` first, for an error.
fn like<'a>(wanted: &str, names: impl Iterator<Item = &'a str>) -> String {
    let wanted = wanted.to_lowercase();
    let start: String = wanted.chars().take(4).collect();
    let mut names: Vec<&str> = names.collect();
    let far = |name: &&str| {
        let name = name.to_lowercase();
        (!name.contains(&wanted), !name.contains(&start))
    };
    names.sort_by_key(far);
    names.dedup();
    names.truncate(12);
    names.join(", ")
}

/// The bone called `name`: one of the names every character has, or the file's own.
pub(crate) fn bone(model: &Model, name: &str) -> Option<usize> {
    let known = model
        .bones
        .iter()
        .find(|(own, _)| own.eq_ignore_ascii_case(name));
    known.map(|(_, node)| *node).or_else(|| {
        let mut nodes = model.nodes.iter();
        nodes.position(|node| node.name.eq_ignore_ascii_case(name))
    })
}

/// All bones called `name`: outfits may each bring wings, with the same names for their bones.
pub(crate) fn bones(model: &Model, name: &str) -> Vec<usize> {
    let Some(first) = bone(model, name) else {
        return Vec::new();
    };
    let nodes = model.nodes.iter().enumerate().skip(first + 1);
    let more = nodes
        .filter(|(_, node)| node.outfit.is_some() && node.name.eq_ignore_ascii_case(name))
        .map(|(at, _)| at);
    std::iter::once(first).chain(more).collect()
}

pub(crate) fn no_bone(model: &Model, name: &str) -> Error {
    let own = model.nodes.iter().map(|node| node.name.as_str());
    let names = model.bones.keys().map(String::as_str).chain(own);
    Error::new(format!(
        "no bone named '{name}'; some there are: {}",
        like(name, names)
    ))
}

impl Motion {
    /// Refuses names this character does not have, and numbers that make no sense.
    pub fn clip(&self, model: &Model) -> Result<Clip> {
        if self.steps.is_empty() {
            return Err(Error::new("the motion has no steps"));
        }
        if self.steps.len() > MAX_STEPS {
            return Err(Error::new(format!("more than {MAX_STEPS} steps")));
        }
        for step in &self.steps {
            step.check(model)?;
        }
        Ok(Clip {
            keys: (self.steps.iter())
                .map(|step| {
                    let mut key = Key::from(step);
                    crate::fingers::own_hinges(model, &step.bones, &mut key.bones);
                    key
                })
                .collect(),
            repeat: self.repeat,
            hammer: self.hammer,
            ..Clip::default()
        })
    }
}

impl Step {
    fn check(&self, model: &Model) -> Result<()> {
        for seconds in [self.seconds, self.wait] {
            if !(0.0..=MAX_SECONDS).contains(&seconds) {
                return Err(Error::new(format!(
                    "seconds and wait must be from 0 to {MAX_SECONDS}"
                )));
            }
        }
        for (name, turn) in &self.bones {
            if bone(model, name).is_none() {
                return Err(no_bone(model, name));
            }
            if turn.iter().any(|degrees| !degrees.is_finite()) {
                return Err(Error::new(format!("{name}: degrees must be numbers")));
            }
        }
        for (name, strength) in &self.faces {
            if model.face(name).is_none() {
                let faces = model.expressions.iter().chain(&model.shapes);
                let names = like(name, faces.map(|face| face.name.as_str()));
                return Err(Error::new(format!(
                    "no face shape named '{name}'; some there are: {names}"
                )));
            }
            if !(0.0..=1.0).contains(strength) {
                return Err(Error::new(format!("{name}: strength must be from 0 to 1")));
            }
        }
        let place = self.place.unwrap_or_default();
        if place.iter().any(|part| !(-FAR..=FAR).contains(part)) {
            return Err(Error::new(format!("place must be within {FAR} metres")));
        }
        if self.turn.is_some_and(|turn| !turn.is_finite()) {
            return Err(Error::new("turn must be a number of degrees"));
        }
        Ok(())
    }
}
