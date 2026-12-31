//! Puts the hands of a ready motion where its file says, on this body and what it wears:
//! at the eyes, before the chest, on the hip. `hands` of a step in `ready.json` and
//! `moods.json`; the arm to it is worked out here.

use std::collections::{BTreeMap, BTreeSet};

use glam::{Quat, Vec3};
use serde::Deserialize;
use serde_json::Value;

use crate::fingers::{Thumb, fingers};
use crate::gesture::{Arm, palm};
use crate::guard::{ARMS, SINK, Skin};
use crate::model::Model;
use crate::order::{Clip, Key, bone, quat};
use crate::pose::Pose;
use crate::reach::{Limb, Turned};
use crate::shell::Shell;
use crate::touch::{self, posed};
use crate::{Error, Result};

/// The body the distances in the files are for, in metres: between the eyes, and an arm.
const EYES: f32 = 0.063;
const ARM: f32 = 0.55;
/// How far a hand may be moved for it to lie on the body, and in what steps, in metres.
const NEAR: f32 = -0.12;
const FAR: f32 = 0.24;
const STEP: f32 = 0.002;
/// A hand put somewhere may be this deep at most: a hood stands around the face.
const HOOD: f32 = 0.045;

/// Where a hand is from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum At {
    /// The eye on its own side.
    Eye,
    Mouth,
    /// Between the shoulders.
    #[default]
    Chest,
    /// Flat on its own hip; nothing else counts then.
    Hip,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize)]
#[serde(rename_all = "lowercase")]
enum With {
    #[default]
    Palm,
    /// The tip of the index finger, and between those of index and middle finger.
    Index,
    Two,
}

/// One hand. Directions and distances go to its own side, up and forward.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Hold {
    at: At,
    off: [f32; 3],
    with: With,
    /// Where the fingers point, where the palm looks, and where the elbow goes.
    along: [f32; 3],
    facing: [f32; 3],
    elbow: [f32; 3],
    /// Goes to the body from the front until it is this far from it; at 0 it lies on it.
    rests: Option<f32>,
    /// Its innermost point is in the middle, where the other hand is.
    meets: bool,
    /// Index to little finger, 0 straight and 1 a fist.
    curl: [f32; 4],
    /// Degrees between two fingers.
    spread: f32,
    thumb: Thumb,
}

/// By `left` and `right`, for each step. A step without them keeps those before it;
/// a hand on the hip just goes along with the arm then.
pub type Holds = Vec<BTreeMap<String, Hold>>;

/// Takes the hands out of the steps of a motion as it is written in our files.
pub fn take(motion: &mut Value) -> Result<Holds> {
    let steps = motion.get_mut("steps").and_then(Value::as_array_mut);
    let mut found = Holds::new();
    for step in steps.into_iter().flatten() {
        let hands = step.as_object_mut().and_then(|step| step.remove("hands"));
        found.push(match hands {
            Some(hands) => {
                serde_json::from_value(hands).map_err(|error| Error::new(error.to_string()))?
            }
            None => {
                let mut same = found.last().cloned().unwrap_or_default();
                same.retain(|_, hold| hold.at != At::Hip);
                same
            }
        });
    }
    Ok(found)
}

/// A left arm on its way to the hip, in the angles of our files, and the fingers there.
const HIP: [[f32; 3]; 3] = [
    [47.0, -72.0, -84.0],
    [-27.0, -97.0, 0.0],
    [-12.0, -10.0, 26.0],
];
const LIGHT: [f32; 4] = [0.2, 0.24, 0.28, 0.35];

fn room(pose: &Pose, node: usize) -> Quat {
    pose.world[node].to_scale_rotation_translation().1
}

/// What does not change from step to step.
struct Body<'a> {
    model: &'a Model,
    rest: &'a Pose,
    hidden: &'a BTreeSet<usize>,
    shell: &'a Shell,
    arms: [Option<(Limb, Skin)>; 2],
}

impl Body<'_> {
    /// The place a hand is from, how that is turned, and how big this body is there.
    fn anchor(&self, pose: &Pose, at: At, side: &str) -> Option<(Vec3, Quat, f32)> {
        let [_, chest, head] = self.shell.nodes();
        let turned = |node: usize| room(pose, node) * room(self.rest, node).inverse();
        let place = |name: String| bone(self.model, &name).map(|node| pose.position(node));
        if at == At::Chest {
            let [left, right] = ["left", "right"].map(|side| place(format!("{side}UpperArm")));
            let hand = |name: &str| {
                bone(self.model, &format!("right{name}")).map(|node| self.rest.position(node))
            };
            let long = hand("UpperArm")?.distance(hand("LowerArm")?)
                + hand("LowerArm")?.distance(hand("Hand")?);
            return Some(((left? + right?) / 2.0, turned(chest), long / ARM));
        }
        let turn = turned(head);
        let eyes = ["left", "right"].map(|side| place(format!("{side}Eye")));
        let (left, right) = match eyes {
            [Some(left), Some(right)] => (left, right),
            _ => {
                let middle = pose.position(head) + turn * Vec3::new(0.0, 0.07, 0.07);
                let aside = turn * Vec3::X * EYES / 2.0;
                (middle + aside, middle - aside)
            }
        };
        let size = (left.distance(right) / EYES).clamp(0.6, 1.8);
        let place = match at {
            At::Mouth => (left + right) / 2.0 - turn * Vec3::Y * 0.068 * size,
            _ if side == "left" => left,
            _ => right,
        };
        Some((place, turn, size))
    }

    /// The bones of one arm that bring its hand to `hold`, as they are in the pose of `key`.
    fn arm(&self, key: &Key, side: usize, hold: &Hold) -> Option<Vec<(String, Quat)>> {
        let names = ARMS[side];
        let (name, out) = [("left", 1.0), ("right", -1.0)][side];
        if hold.at == At::Hip {
            let mut turns = fingers(self.model, (name, out), (LIGHT, 0.0, Thumb::Beside));
            let near = names.iter().zip(HIP);
            turns.extend(near.map(|(name, [x, y, z])| {
                let turn = quat([x, y * out, z * out]);
                ((*name).to_owned(), turn)
            }));
            let mut near = key.clone();
            near.set(&turns);
            let pose = posed(self.model, self.rest, &near);
            let laid = (names, out);
            let laid = touch::lay(self.model, self.rest, &pose, &near, self.hidden, laid)?;
            turns.truncate(turns.len() - names.len());
            turns.extend(laid.map(|(name, turn)| (name.to_owned(), turn)));
            return Some(turns);
        }
        let mut turns = fingers(
            self.model,
            (name, out),
            (hold.curl, hold.spread, hold.thumb),
        );
        let mut hanging = key.clone();
        hanging.set(&turns);
        // From an arm that hangs down, as it comes from there.
        hanging.set(&[
            (names[0].to_owned(), quat([0.0, 0.0, -72.0 * out])),
            (names[1].to_owned(), Quat::IDENTITY),
            (names[2].to_owned(), Quat::IDENTITY),
        ]);
        let start = posed(self.model, self.rest, &hanging);
        let (limb, skin) = self.arms[side].as_ref()?;
        let (place, turn, size) = self.anchor(&start, hold.at, name)?;
        let own = |[aside, up, ahead]: [f32; 3]| turn * Vec3::new(aside * out, up, ahead);
        let aim = palm(own(hold.along), own(hold.facing));
        let shoulder = start.position(limb.upper);
        let reach = |wrist: Vec3| {
            let ways = crate::reach::bend(wrist - shoulder, limb.lengths, own(hold.elbow));
            let aim = Arm {
                level: 1.0,
                upper: ways.0,
                fore: ways.1,
                palm: aim,
                curl: [0.0; 4],
            };
            let mut pose = start.clone();
            let mut turned = Turned::default();
            let most = std::f32::consts::TAU;
            let torso = Quat::IDENTITY;
            limb.reach(self.model, &mut pose, &aim, torso, (&mut turned, most));
            pose.update(self.model);
            pose
        };
        let mut wrist = place + own(hold.off) * size;
        let hand = skin.nodes[2];
        // The hand is turned the same wherever it is, so the rest is only moving it.
        let pose = reach(wrist);
        let at = pose.position(hand);
        wrist -= self.tip(&pose, name, hold.with)? - at;
        let points: Vec<Vec3> = skin
            .places(&pose)
            .filter(|p| p.1 >= 1.0)
            .map(|p| p.0 - at)
            .collect();
        if hold.meets {
            let [_, chest, _] = self.shell.nodes();
            let across = room(&pose, chest) * room(self.rest, chest).inverse() * Vec3::X * out;
            let (middle, _, _) = self.anchor(&pose, At::Chest, name)?;
            // Thumbs may cross.
            let inner = skin.fingers(self.model, &pose);
            let inner = inner.map(|p| (wrist + p - at - middle).dot(across));
            wrist -= across * (inner.fold(f32::MAX, f32::min) + SINK / 2.0);
        }
        if let Some(gap) = hold.rests {
            let moved = self.shell.moved(&pose);
            let free = |by: f32| {
                let deep = points.iter().map(|p| {
                    let place = wrist + *p + turn * Vec3::Z * by;
                    self.shell.deep(&moved, place).0
                });
                deep.fold(f32::MIN, f32::max) < SINK - gap * size
            };
            // Roughly, and from there closely.
            let by = [6.0 * STEP, STEP].into_iter().fold(FAR, |from, step| {
                let steps = ((from - NEAR) / step) as usize;
                let by = (0..steps).map(|at| from - at as f32 * step);
                by.take_while(|by| free(*by)).last().unwrap_or(from)
            });
            wrist += turn * Vec3::Z * by;
        } else {
            // Beside a wider head than the one it was written for.
            let moved = self.shell.moved(&pose);
            for _ in 0..4 {
                let all = points.iter().map(|p| self.shell.deep(&moved, wrist + *p));
                match all.max_by(|a, b| a.0.total_cmp(&b.0)) {
                    Some((deep, way)) if deep > HOOD => wrist += way * (deep - HOOD),
                    _ => break,
                }
            }
        }
        let pose = reach(wrist);
        turns.extend(names.into_iter().filter_map(|name| {
            let node = bone(self.model, name)?;
            let (axes, own) = (room(self.rest, node), self.model.nodes[node].rest.rotation);
            let turn = axes * own.inverse() * pose.local[node].rotation * axes.inverse();
            Some((name.to_owned(), turn.normalize()))
        }));
        Some(turns)
    }

    /// The part of the hand that goes to the place.
    fn tip(&self, pose: &Pose, side: &str, with: With) -> Option<Vec3> {
        let at =
            |name: &str| bone(self.model, &format!("{side}{name}")).map(|node| pose.position(node));
        // A bone lies at the beginning of the last joint, which is nearly as long as the one
        // before it.
        let end = |finger: &str| {
            let [before, last] = ["Intermediate", "Distal"].map(|j| at(&format!("{finger}{j}")));
            let last = last?;
            Some(last + (last - before?) * 0.95)
        };
        let hand = at("Hand")?;
        match with {
            With::Palm => {
                Some(at("MiddleProximal").map_or(hand, |knuckle| hand.lerp(knuckle, 0.8)))
            }
            With::Index => end("Index").or(Some(hand)),
            With::Two => match (end("Index"), end("Middle")) {
                (Some(a), Some(b)) => Some((a + b) / 2.0),
                _ => Some(hand),
            },
        }
    }
}

impl Key {
    /// Puts these turns in the place of those of the same bones.
    fn set(&mut self, turns: &[(String, Quat)]) {
        self.bones
            .retain(|(name, _)| turns.iter().all(|(new, _)| new != name));
        self.bones.extend_from_slice(turns);
    }
}

/// Brings the hands of `clip` to `holds`, one of them for each step.
pub fn place(
    model: &Model,
    rest: &Pose,
    hidden: &BTreeSet<usize>,
    shell: &Shell,
    (clip, holds): (&mut Clip, &Holds),
) {
    let body = Body {
        model,
        rest,
        hidden,
        shell,
        arms: [(0, "left", 1.0), (1, "right", -1.0)].map(|(at, side, out)| {
            let skin = Skin::find(model, rest, ARMS[at]);
            Limb::find(model, rest, side, out).zip(skin)
        }),
    };
    // A step says only what it changes.
    let mut whole = Key::default();
    for (key, hands) in clip.keys.iter_mut().zip(holds) {
        whole.set(&key.bones);
        for (at, side) in ["left", "right"].into_iter().enumerate() {
            let turns = hands.get(side).and_then(|hold| body.arm(&whole, at, hold));
            let placed = turns.is_some();
            if let Some(turns) = turns {
                key.set(&turns);
                whole.set(&turns);
            }
            let known = |(name, _): &(String, Quat)| ARMS[at].iter().any(|own| own == name);
            // What this pose needs is no fault: a forearm at an open cloak, say.
            if let Some((_, skin)) = &body.arms[at]
                && whole.bones.iter().any(known)
            {
                let sunk = skin.sunk(shell, &posed(model, rest, &whole));
                let most = if placed { HOOD } else { f32::MAX };
                let [hand, fore] = &mut clip.sunk[at];
                *hand = hand.max(sunk[0].min(most));
                *fore = fore.max(sunk[1]);
            }
        }
    }
}
