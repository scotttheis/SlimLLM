//! Brings finger tips together in the hearts, on whatever hands the character has: the angles
//! in the files cannot know how long its fingers are.

use std::collections::BTreeSet;

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::order::{Clip, Key, bone};
use crate::pose::Pose;
use crate::touch::{carried, points, posed};

const THUMB: [&str; 3] = ["ThumbMetacarpal", "ThumbProximal", "ThumbDistal"];
const INDEX: [&str; 3] = ["IndexProximal", "IndexIntermediate", "IndexDistal"];
/// Rounds of getting nearer, and the most one joint turns in one of them, in radians.
const ROUNDS: usize = 24;
const MOST: f32 = 0.12;
/// How far inside the skin of a finger tip the meeting point is, in metres.
const INSIDE: f32 = 0.004;

/// A finger: its joints, and its tip as the last of them carries it.
#[derive(Clone, Copy)]
pub(crate) struct Finger {
    pub(crate) joints: [usize; 3],
    tip: Vec3,
}

pub(crate) fn chain(model: &Model, rest: &Pose, side: &str, names: [&str; 3]) -> Option<Finger> {
    let [a, b, c] = names.map(|name| bone(model, &format!("{side}{name}")));
    let joints = [a?, b?, c?];
    let [_, before, last] = joints.map(|node| rest.position(node));
    // The tip is where its skin ends, a little inside so that two of them press together.
    // Without skin of its own: a little short of a whole joint past the last bone.
    let held = carried(model, &[&format!("{side}{}", names[2])]);
    let skin = points(model, rest, &BTreeSet::new(), &held, (0.6, true));
    let far = |point: &Vec3| point.distance_squared(last);
    let tip = skin.into_iter().max_by(|a, b| far(a).total_cmp(&far(b)));
    let tip = tip.map_or(last + (last - before) * 0.65, |tip| {
        tip - (tip - last).normalize_or_zero() * INSIDE
    });
    let tip = rest.world[joints[2]].inverse().transform_point3(tip);
    Some(Finger { joints, tip })
}

fn end(pose: &Pose, finger: Finger) -> Vec3 {
    pose.world[finger.joints[2]].transform_point3(finger.tip)
}

/// Turns the joints of one finger, the outer ones first, until its end is at `target`.
pub(crate) fn reach(model: &Model, pose: &mut Pose, finger: Finger, target: Vec3) {
    for _ in 0..ROUNDS {
        for node in finger.joints.into_iter().rev() {
            let joint = pose.position(node);
            let (Some(now), Some(to)) = (
                (end(pose, finger) - joint).try_normalize(),
                (target - joint).try_normalize(),
            ) else {
                continue;
            };
            let (axis, angle) = Quat::from_rotation_arc(now, to).to_axis_angle();
            pose.turn(model, node, Quat::from_axis_angle(axis, angle.min(MOST)));
        }
    }
}

/// The turns that give these bones the pose they now have, as a step writes them.
pub(crate) fn keep(
    model: &Model,
    rest: &Pose,
    pose: &Pose,
    key: &mut Key,
    nodes: [usize; 3],
    names: [String; 3],
) {
    for (node, name) in nodes.into_iter().zip(names) {
        let axes = rest.world[node].to_scale_rotation_translation().1;
        let own = model.nodes[node].rest.rotation;
        let turn = axes * own.inverse() * pose.local[node].rotation * axes.inverse();
        key.bones.retain(|(known, _)| *known != name);
        key.bones.push((name, turn.normalize()));
    }
}

/// For `heart-hands` the two thumbs meet in the middle, for `finger-heart` the right thumb
/// and index cross.
pub(crate) fn close(model: &Model, rest: &Pose, name: &str, clip: &mut Clip) {
    let both = match name {
        "heart-hands" => true,
        "finger-heart" => false,
        _ => return,
    };
    let names = |side: &str, finger: [&str; 3]| finger.map(|joint| format!("{side}{joint}"));
    let mut whole = Key::default();
    for key in &mut clip.keys {
        for (name, turn) in &key.bones {
            whole.bones.retain(|(known, _)| known != name);
            whole.bones.push((name.clone(), *turn));
        }
        let mut pose = posed(model, rest, &whole);
        if both {
            let (Some(left), Some(right)) = (
                chain(model, rest, "left", THUMB),
                chain(model, rest, "right", THUMB),
            ) else {
                return;
            };
            let middle = (end(&pose, left) + end(&pose, right)) / 2.0;
            for (side, thumb) in [("left", left), ("right", right)] {
                let past = (middle - end(&pose, thumb)).normalize_or_zero() * 0.002;
                reach(model, &mut pose, thumb, middle + past);
                keep(model, rest, &pose, key, thumb.joints, names(side, THUMB));
            }
        } else {
            let (Some(thumb), Some(index)) = (
                chain(model, rest, "right", THUMB),
                chain(model, rest, "right", INDEX),
            ) else {
                return;
            };
            // The thumb comes as near the point between them as it can, and the index goes to
            // where it got, a little past it, so that they cross.
            let middle = (end(&pose, thumb) + end(&pose, index)) / 2.0;
            reach(model, &mut pose, thumb, middle);
            keep(model, rest, &pose, key, thumb.joints, names("right", THUMB));
            let there = end(&pose, thumb);
            let past = (there - end(&pose, index)).normalize_or_zero() * 0.003;
            reach(model, &mut pose, index, there + past);
            keep(model, rest, &pose, key, index.joints, names("right", INDEX));
        }
    }
}
