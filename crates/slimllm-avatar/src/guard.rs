//! Keeps the hands and forearms of a playing motion out of the body and clothes, at every
//! moment of it: where one would go in, the arm bends a little further out.

use std::sync::Arc;

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::order::{Clip, bone};
use crate::pose::Pose;
use crate::reach::bend;
use crate::shell::Shell;

/// A hand on something presses this far in, in metres.
pub const SINK: f32 = 0.004;
/// The push out begins softly over this depth.
const SOFT: f32 = 0.008;
/// Seconds until an arm is watched in full.
const START: f32 = 0.25;
/// An arm this long, as a part of its whole length, counts as straight; it counts as bent when
/// it is shorter by the other.
const STRAIGHT: f32 = 0.985;
const BENT: f32 = 0.06;
/// How quickly the push follows, per second.
const QUICK: f32 = 45.0;
/// Points on each hand and forearm that are looked at.
const HAND: usize = 260;
const FORE: usize = 60;
/// The forearm counts from here on; an elbow may lie at the waist.
const FROM: f32 = 0.35;

/// How deep a hand and its forearm are, or may be.
pub type Sunk = [f32; 2];

pub const ARMS: [[&str; 3]; 2] = [
    ["leftUpperArm", "leftLowerArm", "leftHand"],
    ["rightUpperArm", "rightLowerArm", "rightHand"],
];

/// The surface of one hand and forearm.
#[derive(Clone, Debug, PartialEq)]
pub struct Skin {
    pub nodes: [usize; 3],
    /// Each point: the bone it goes with, where it is seen from that, and how far it is down
    /// the forearm, 1 for all of the hand.
    points: Vec<(usize, Vec3, f32)>,
}

impl Skin {
    pub fn find(model: &Model, rest: &Pose, names: [&str; 3]) -> Option<Self> {
        let nodes = [
            bone(model, names[0])?,
            bone(model, names[1])?,
            bone(model, names[2])?,
        ];
        let [_, elbow, wrist] = nodes.map(|node| rest.position(node));
        let hand = crate::touch::carried(model, &[names[2]]);
        let fore = crate::touch::carried(model, &[names[1]]);
        let line = wrist - elbow;
        let (mut hands, mut fores) = (Vec::new(), Vec::new());
        for part in model.parts.iter().filter(|part| !part.prop) {
            let skin = part.skin.and_then(|skin| model.skins.get(skin));
            for (i, point) in part.positions.iter().enumerate() {
                let pairs = part.joints[i].iter().zip(part.weights[i]);
                let Some((joint, weight)) = pairs.max_by(|a, b| a.1.total_cmp(&b.1)) else {
                    continue;
                };
                let joint = usize::from(*joint);
                let (node, own) = match skin {
                    Some(skin) => (
                        skin.joints[joint],
                        skin.inverse_bind[joint].transform_point3(*point),
                    ),
                    None => (part.node, *point),
                };
                if hand[node] && weight >= 0.5 {
                    hands.push((node, own, 1.0));
                } else if fore[node] && weight >= 0.5 {
                    let at = rest.world[node].transform_point3(own) - elbow;
                    let part = at.dot(line) / line.length_squared().max(1e-6);
                    if part > FROM {
                        fores.push((node, own, part.min(1.0)));
                    }
                }
            }
        }
        let mut points = Vec::with_capacity(HAND + FORE);
        for (all, most) in [(hands, HAND), (fores, FORE)] {
            let each = all.len().div_ceil(most).max(1);
            points.extend(all.into_iter().step_by(each));
        }
        Some(Self { nodes, points })
    }

    /// Where the points are in `pose`; the last number as above.
    pub fn places<'a>(&'a self, pose: &'a Pose) -> impl Iterator<Item = (Vec3, f32)> + 'a {
        let points = self.points.iter();
        points.map(|(node, own, part)| (pose.world[*node].transform_point3(*own), *part))
    }

    /// The points of the hand but for the thumb.
    pub fn fingers<'a>(
        &'a self,
        model: &'a Model,
        pose: &'a Pose,
    ) -> impl Iterator<Item = Vec3> + 'a {
        let thumb = ["leftThumbMetacarpal", "rightThumbMetacarpal"];
        let thumb = crate::touch::carried(model, &thumb);
        let points = self.points.iter();
        let points = points.filter(move |(node, _, part)| *part >= 1.0 && !thumb[*node]);
        points.map(|(node, own, _)| pose.world[*node].transform_point3(*own))
    }

    /// How deep the hand and the forearm are in `shell`.
    pub fn sunk(&self, shell: &Shell, pose: &Pose) -> Sunk {
        let moved = shell.moved(pose);
        let mut most = Sunk::default();
        for (place, part) in self.places(pose) {
            let most = &mut most[usize::from(part < 1.0)];
            *most = most.max(shell.deep(&moved, place).0);
        }
        most
    }

    /// How far the wrist has to go for the arm to be outside of `shell`, but for `sunk`.
    fn out(&self, shell: &Shell, pose: &Pose, sunk: Sunk) -> Vec3 {
        let moved = shell.moved(pose);
        let (mut most, mut way, mut all) = (0.0_f32, Vec3::ZERO, 0.0);
        for (place, part) in self.places(pose) {
            let (deep, out) = shell.deep(&moved, place);
            let may = sunk[usize::from(part < 1.0)].max(SINK);
            let deep = (deep - may).max(0.0) / part;
            if deep > 0.0 {
                // The deepest count most, and none of them suddenly.
                let weight = deep * deep;
                way += out * weight;
                all += weight;
                most = most.max(deep);
            }
        }
        if all <= 0.0 {
            return Vec3::ZERO;
        }
        let push = if most < SOFT {
            most * most / (2.0 * SOFT)
        } else {
            most - SOFT / 2.0
        };
        // Between two things there is no way out, and coming near that nothing jumps.
        let way = way / all;
        way / way.length().max(0.5) * push
    }

    /// Moves the wrist by `by`; the hand stays turned as it is.
    fn shift(&self, model: &Model, pose: &mut Pose, by: Vec3) {
        let room = |pose: &Pose, node: usize| pose.world[node].to_scale_rotation_translation().1;
        let [upper, lower, hand] = self.nodes;
        let was = room(pose, hand);
        let [shoulder, elbow, wrist] = self.nodes.map(|node| pose.position(node));
        let lengths = [shoulder.distance(elbow), elbow.distance(wrist)];
        let (from, to) = (wrist - shoulder, wrist + by - shoulder);
        let (Some(line), Some(way)) = (from.try_normalize(), to.try_normalize()) else {
            return;
        };
        // A straight arm goes out as a whole: made shorter, its elbow would jump out.
        let straight = from.length() / (lengths[0] + lengths[1]);
        let part = ((STRAIGHT - straight) / BENT).clamp(0.0, 1.0);
        let long = from.length() + (to.length() - from.length()) * part;
        let whole = Quat::from_rotation_arc(line, way);
        let was_upper = whole * (elbow - shoulder);
        let mut first = whole;
        if part > 0.0 {
            let ways = bend(way * long, lengths, was_upper);
            first = Quat::from_rotation_arc(was_upper.normalize_or(ways.0), ways.0) * whole;
        }
        pose.lean(upper, first);
        pose.place(model);
        if part > 0.0 {
            let (elbow, wrist) = (pose.position(lower), pose.position(hand));
            let goal = shoulder + way * long - elbow;
            let now = (wrist - elbow).normalize_or(way);
            pose.lean(lower, Quat::from_rotation_arc(now, goal.normalize_or(now)));
            pose.place(model);
        }
        let now = room(pose, hand);
        pose.lean(hand, was * now.inverse());
        pose.place(model);
    }
}

#[derive(Clone, Debug, Default)]
pub struct Guard {
    shell: Option<Arc<Shell>>,
    arms: Vec<Skin>,
    /// How much each arm is watched, from 0 to 1.
    level: [f32; 2],
    /// What each may do now, and is to do.
    sunk: [Sunk; 2],
    goal: [Sunk; 2],
    /// How far each wrist is pushed out now, and how fast that changes.
    push: [(Vec3, Vec3); 2],
    seconds: f32,
    /// The bones it moved, as they were without that.
    pub own: Vec<(usize, Quat)>,
}

impl Guard {
    /// From now on for this motion, unless it leaves the arms alone.
    pub fn take(&mut self, clip: &Clip) {
        let arms = ARMS.as_flattened();
        let moves = |name: &str| arms.iter().any(|arm| arm.eq_ignore_ascii_case(name));
        let mut bones = clip.keys.iter().flat_map(|key| &key.bones);
        if clip.shell.is_some() || bones.any(|(name, _)| moves(name)) {
            self.shell.clone_from(&clip.shell);
            self.goal = clip.sunk;
        }
    }

    /// `held` tells whether a bone is held, and when it is let go how much of that is done.
    pub fn step(
        &mut self,
        model: &Model,
        seconds: f32,
        held: impl Fn(usize) -> Option<Option<f32>>,
    ) {
        self.seconds = seconds;
        if self.shell.is_none() {
            self.level = [0.0; 2];
            return;
        }
        if self.arms.is_empty() {
            let rest = Pose::rest(model);
            let arms = ARMS.iter().map(|names| Skin::find(model, &rest, *names));
            self.arms = arms.collect::<Option<_>>().unwrap_or_default();
        }
        let sunk = self.sunk.as_flattened_mut().iter_mut();
        for (now, goal) in sunk.zip(self.goal.as_flattened()) {
            *now += (goal - *now) * (seconds / START).min(1.0);
        }
        for (level, arm) in self.level.iter_mut().zip(&self.arms) {
            *level = match held(arm.nodes[0]) {
                Some(None) => (*level + seconds / START).min(1.0),
                Some(Some(gone)) => level.min(2.0 * (1.0 - gone)),
                None => 0.0,
            };
        }
    }

    /// `world` need not be right; afterwards it is, but for the helper bones.
    pub fn apply(&mut self, model: &Model, pose: &mut Pose) {
        self.own.clear();
        let Some(shell) = self.shell.as_ref() else {
            return;
        };
        pose.place(model);
        for (at, arm) in self.arms.iter().enumerate() {
            let level = self.level[at] * self.level[at] * (3.0 - 2.0 * self.level[at]);
            let (push, speed) = &mut self.push[at];
            if level <= 0.0 && push.length_squared() < 1e-8 {
                (*push, *speed) = (Vec3::ZERO, Vec3::ZERO);
                continue;
            }
            let own = arm.nodes.map(|node| pose.local[node].rotation);
            let was = pose.position(arm.nodes[2]);
            for _ in 0..3 {
                let by = arm.out(shell, pose, self.sunk[at]) * level;
                if by.length_squared() < 1e-8 {
                    break;
                }
                arm.shift(model, pose, by);
            }
            // The push follows what is needed without a jolt.
            let goal = pose.position(arm.nodes[2]) - was;
            let fade = (-QUICK * self.seconds).exp();
            let off = *push - goal;
            let swing = (*speed + off * QUICK) * self.seconds;
            *push = goal + (off + swing) * fade;
            *speed = (*speed - swing * QUICK) * fade;
            for (node, own) in arm.nodes.into_iter().zip(own) {
                self.own.push((node, own));
                pose.local[node].rotation = own;
            }
            pose.place(model);
            arm.shift(model, pose, *push);
        }
    }
}
