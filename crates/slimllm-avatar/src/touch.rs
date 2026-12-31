//! Fits a ready motion to what this character is wearing now: a hand on the hip rests on
//! whatever covers it.

use std::collections::{BTreeSet, HashMap};

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::order::{Key, bone};
use crate::pose::Pose;
use crate::reach::{Limb, bend};

/// The side of a square of the body's surface, in metres.
const CELL: f32 = 0.012;
/// Hands on the hips press this far in.
const SINK: f32 = 0.008;
/// From the middle of a wrist to the side of the hand that lies on the body, in metres.
const WRIST: f32 = 0.022;
/// How far above the top of the leg a hand on the hip is, in lengths of the leg.
const ABOVE_HIP: f32 = 0.11;
/// How far the wrist may tip for the fingers to lie on the body, in degrees.
const TIP: i16 = 45;

/// The character as the step `key` has it, from its file's pose.
pub(crate) fn posed(model: &Model, rest: &Pose, key: &Key) -> Pose {
    let mut pose = rest.clone();
    for (name, turn) in &key.bones {
        if let Some(node) = bone(model, name) {
            let axes = rest.world[node].to_scale_rotation_translation().1;
            let own = model.nodes[node].rest.rotation;
            pose.local[node].rotation = (own * axes.inverse() * *turn * axes).normalize();
        }
    }
    pose.update(model);
    pose
}

/// For each node whether it is one of these or carried by them.
pub(crate) fn carried(model: &Model, these: &[&str]) -> Vec<bool> {
    let these: Vec<usize> = these.iter().filter_map(|name| bone(model, name)).collect();
    let mut below = vec![false; model.nodes.len()];
    for &node in &model.order {
        let parent = model.nodes[node].parent.is_some_and(|parent| below[parent]);
        below[node] = parent || these.contains(&node);
    }
    below
}

/// The shown points that `these` nodes hold by `least` or more, or by less than it.
pub(crate) fn points(
    model: &Model,
    pose: &Pose,
    hidden: &BTreeSet<usize>,
    these: &[bool],
    (least, more): (f32, bool),
) -> Vec<Vec3> {
    let mut found = Vec::new();
    for (at, part) in model.parts.iter().enumerate() {
        if part.prop || hidden.contains(&at) {
            continue;
        }
        let skin = part.skin.and_then(|skin| model.skins.get(skin));
        let node = |joint: usize| skin.map_or(part.node, |skin| skin.joints[joint]);
        let joints: Vec<_> = pose.joints(model, part).collect();
        for (i, point) in part.positions.iter().enumerate() {
            let pairs = || {
                let pairs = part.joints[i].iter().zip(part.weights[i]);
                pairs.filter(|(_, weight)| *weight > 0.0)
            };
            let held: f32 = pairs()
                .filter(|(joint, _)| these[node(usize::from(**joint))])
                .map(|(_, weight)| weight)
                .sum();
            if (held >= least) == more {
                let place = pairs().map(|(joint, weight)| {
                    weight * joints[usize::from(*joint)].transform_point3(*point)
                });
                found.push(place.sum());
            }
        }
    }
    found
}

/// How far the body reaches in one direction, square by square.
struct Surface(HashMap<(i32, i32), f32>);

fn square(a: f32, b: f32) -> (i32, i32) {
    ((a / CELL).floor() as i32, (b / CELL).floor() as i32)
}

impl Surface {
    /// `of`: a point as two numbers across the surface and one towards the arms.
    fn new(points: impl Iterator<Item = (f32, f32, f32)>) -> Self {
        let mut map = HashMap::new();
        for (a, b, far) in points {
            let (i, j) = square(a, b);
            // Small gaps between the points are closed.
            for i in i - 1..=i + 1 {
                for j in j - 1..=j + 1 {
                    let most = map.entry((i, j)).or_insert(f32::MIN);
                    *most = most.max(far);
                }
            }
        }
        Self(map)
    }

    fn at(&self, a: f32, b: f32) -> Option<f32> {
        self.0.get(&square(a, b)).copied()
    }
}

/// The value that `percent` of the values are below.
fn part(mut values: Vec<f32>, percent: usize) -> Option<f32> {
    values.sort_by(f32::total_cmp);
    values
        .get(values.len().saturating_sub(1) * percent / 100)
        .copied()
}

/// The body and clothes as the step `pose` shows them, without arms and head.
fn body(model: &Model, pose: &Pose, hidden: &BTreeSet<usize>) -> Vec<Vec3> {
    let without = carried(model, &["leftUpperArm", "rightUpperArm", "head"]);
    points(model, pose, hidden, &without, (0.3, false))
}

/// The new turns of one arm that lay its hand on the body, in the order upper, lower, hand.
pub(crate) fn lay(
    model: &Model,
    rest: &Pose,
    pose: &Pose,
    key: &Key,
    hidden: &BTreeSet<usize>,
    (names, out): ([&'static str; 3], f32),
) -> Option<[(&'static str, Quat); 3]> {
    let nodes = [
        bone(model, names[0])?,
        bone(model, names[1])?,
        bone(model, names[2])?,
    ];
    let [shoulder, elbow, wrist] = nodes.map(|node| pose.position(node));
    let body = body(model, pose, hidden);
    let side = body.iter().filter(|p| p.x * out > 0.0);
    let side = Surface::new(side.map(|p| (p.y, p.z, p.x * out)));
    let held = carried(model, &[names[2]]);
    let hand = points(model, pose, hidden, &held, (0.6, true));

    // The wrist goes to the side of the body at its height, the elbow stays on its side.
    let mut to = wrist;
    // Just above the hip bones, however long the arms are.
    let leg = if out > 0.0 {
        "leftUpperLeg"
    } else {
        "rightUpperLeg"
    };
    if let Some(leg) = bone(model, leg) {
        let above = crate::legs::length(model, rest).map_or(0.1, |long| long * ABOVE_HIP);
        to.y = pose.position(leg).y + above;
    }
    to.x = out * (side.at(to.y, to.z)? + WRIST);
    let lengths = [shoulder.distance(elbow), elbow.distance(wrist)];
    let (upper, fore) = bend(to - shoulder, lengths, Vec3::new(out, 0.0, -0.6));
    let to = shoulder + upper * lengths[0] + fore * lengths[1];
    let first = Quat::from_rotation_arc((elbow - shoulder).normalize(), upper);
    let second = Quat::from_rotation_arc((first * (wrist - elbow)).normalize(), fore);

    // The palm lies on the side, the fingers go forwards and a little down.
    let room = |pose: &Pose, node: usize| pose.world[node].to_scale_rotation_translation().1;
    let along = Vec3::new(-0.15 * out, -0.5, 0.85).normalize();
    let facing = Vec3::new(-out, -0.1, 0.0).normalize();
    let now = room(pose, nodes[2]);
    let limb = Limb::find(model, rest, names[2].trim_end_matches("Hand"), out);
    let flat = limb.and_then(|limb| limb.turned_to(along, facing));
    let flat = flat.map_or(Quat::IDENTITY, |flat| flat * now.inverse());

    // Then the wrist tips until the fingers rest on it too.
    let axis = along.cross(facing).normalize_or(Vec3::Y);
    let tipped = |degrees: i16| Quat::from_axis_angle(axis, f32::from(degrees).to_radians()) * flat;
    let best = (-TIP..=TIP).step_by(3).min_by_key(|&degrees| {
        let turn = tipped(degrees);
        let deep = hand.iter().filter_map(|point| {
            let p = to + turn * (*point - wrist);
            side.at(p.y, p.z).map(|most| most - p.x * out)
        });
        let off = part(deep.collect(), 95).map_or(1.0, |deep| (deep - SINK).abs());
        ((off + 0.000_1 * f32::from(degrees.abs())) * 1e6) as i64
    })?;
    let tip = tipped(best);

    // As turns of each bone against the one that carries it.
    let [was_upper, was_lower, was_hand] =
        nodes.map(|node| room(pose, node) * room(rest, node).inverse());
    let now_upper = first * was_upper;
    let now_lower = second * first * was_lower;
    let own = |name: &str| {
        let own = key.bones.iter().find(|(bone, _)| bone == name);
        own.map_or(Quat::IDENTITY, |(_, turn)| *turn)
    };
    Some([
        // What carries the upper arm has turned too.
        (names[0], {
            let carried = was_upper * own(names[0]).inverse();
            carried.inverse() * now_upper
        }),
        (names[1], now_upper.inverse() * now_lower),
        (names[2], now_lower.inverse() * tip * was_hand),
    ])
}
