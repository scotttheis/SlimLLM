//! The motions that come with the app, for a model that would rather name one than write it.
//! They are in `ready.json`, written the way a model writes its own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::Value;

use crate::feel::{FEELINGS, feeling};
use crate::guard::ARMS;
use crate::legs;
use crate::limbs::Limb;
use crate::model::Model;
use crate::order::{Clip, Motion, bone};
use crate::place::{self, Holds, place};
use crate::pose::Pose;
use crate::shell::Shell;
use crate::{Error, Result};

/// The leg the places in the file were made for, in metres.
const LEG: f32 = 0.85;

pub const READY: [&str; 47] = [
    "sit",
    "dance",
    "jump",
    "spin",
    "cheer",
    "stretch",
    "look-around",
    "salute",
    "hands-up",
    "walk",
    "middle-finger",
    "v-sign",
    "okay",
    "thumbs-up",
    "palm",
    "beckon",
    "point-at-you",
    "cute",
    "alluring",
    "you-thought",
    "slow-clap",
    "thumbs-down",
    "innocent",
    "villain",
    "watching-you",
    "cursed-thumbs-up",
    "eye-roll",
    "glitch",
    "facepalm",
    "finger-guns",
    "air-quotes",
    "mock-apology",
    "bonk",
    "heart-hands",
    "clap",
    "finger-heart",
    "shaka",
    "raised-fist",
    "hands-on-hips",
    "hands-over-face",
    "finger-salute",
    "prayer",
    "finger-wag",
    "wings-flap",
    "wings-open",
    "wings-fold",
    "tail-swish",
];

/// These are played just as they are written: to be made anew.
const AS_WRITTEN: [&str; 2] = ["dance", "sit"];
/// These stay as they end, until something else moves the same bones.
const STAY: [&str; 2] = ["wings-open", "wings-fold"];

/// One of [`READY`] or [`FEELINGS`] for this character: what it has no bone or face for is
/// left out.
pub fn ready(model: &Model, name: &str) -> Result<Clip> {
    ready_worn(model, name, &BTreeSet::new())
}

/// The same, fitted to what it wears: the parts in `hidden` are not there. Motions of wings and
/// tails are only for who has them on.
pub fn ready_worn(model: &Model, name: &str, hidden: &BTreeSet<usize>) -> Result<Clip> {
    let name = if name == "finger-salute" {
        "salute"
    } else {
        name
    };
    if let Some(limb) = Limb::moved_by(name).filter(|limb| !limb.shows(model, hidden)) {
        let limb = limb.word();
        return Err(Error::new(format!(
            "it has no {limb} that can move now; put on an outfit that has them first"
        )));
    }
    let (mut clip, holds) = if FEELINGS.contains(&name) {
        feeling(model, name, |name| fitted(model, name))?
    } else {
        let (motion, holds) = fitted(model, name)?;
        (motion.clip(model)?, holds)
    };
    clip.gives_way = true;
    clip.hold = STAY.contains(&name);
    if AS_WRITTEN.contains(&name) {
        clip.halts = true;
        return Ok(clip);
    }
    let arms = ARMS.as_flattened();
    let mut bones = clip.keys.iter().flat_map(|key| &key.bones);
    let moves = bones.any(|(name, _)| arms.contains(&name.as_str()));
    if !moves && holds.iter().all(BTreeMap::is_empty) {
        return Ok(clip);
    }
    let rest = Pose::rest(model);
    if let Some(shell) = Shell::new(model, &rest, hidden) {
        place(model, &rest, hidden, &shell, (&mut clip, &holds));
        clip.shell = Some(Arc::new(shell));
    }
    crate::pinch::close(model, &rest, name, &mut clip);
    crate::face::wrap(model, &rest, hidden, name, &mut clip);
    Ok(clip)
}

fn fitted(model: &Model, name: &str) -> Result<(Motion, Holds)> {
    let wrong = |error: serde_json::Error| Error::new(error.to_string());
    let mut all: BTreeMap<String, Value> =
        serde_json::from_str(include_str!("ready.json")).map_err(wrong)?;
    let mut motion = all
        .remove(name)
        .ok_or_else(|| Error::new(format!("no motion named '{name}'")))?;
    let holds = place::take(&mut motion)?;
    let mut motion: Motion = serde_json::from_value(motion).map_err(wrong)?;
    let rest = Pose::rest(model);
    let size = legs::length(model, &rest).unwrap_or(LEG) / LEG;
    for step in &mut motion.steps {
        step.bones.retain(|name, _| bone(model, name).is_some());
        step.faces.retain(|name, _| model.face(name).is_some());
        step.place = step.place.map(|at| at.map(|part| part * size));
    }
    Ok((motion, holds))
}
