//! Wraps the hands of `hands-over-face` around the face this character has: each joint bends
//! until its part of the finger lies on the skin, and the thumbs go to the cheeks.

use std::collections::{BTreeSet, HashMap};

use glam::{Mat4, Quat, Vec3};

use crate::model::Model;
use crate::order::{Clip, Key, bone};
use crate::pinch::{chain, keep, reach};
use crate::pose::Pose;
use crate::touch::{carried, points, posed};

/// The side of a square of the face, in metres.
const CELL: f32 = 0.004;
/// How far a finger presses into the face, in metres.
const PRESS: f32 = 0.0015;
/// The degrees each joint may bend away from the face and towards it, from how it is written.
/// The knuckle gives way backwards most, so a finger stays one soft curve.
const BEND: [(i16, i16); 3] = [(-60, 45), (-30, 30), (-20, 18)];
/// And how far it bends where there is no face under it.
const FREE: i16 = 10;
/// Where a thumb lies, from the eye of its side: outwards and down, in metres.
const CHEEK: (f32, f32) = (0.022, 0.058);
/// How far before the skin the end of the thumb's last bone lies: the thumb's own thickness.
const PAD: f32 = 0.0065;

const FINGERS: [&str; 4] = ["Index", "Middle", "Ring", "Little"];
const JOINTS: [&str; 3] = ["Proximal", "Intermediate", "Distal"];
const THUMB: [&str; 3] = ["ThumbMetacarpal", "ThumbProximal", "ThumbDistal"];

/// The front of the head in its file's pose, square by square.
struct Face(HashMap<(i32, i32), f32>);

fn square(x: f32, y: f32) -> (i32, i32) {
    ((x / CELL).floor() as i32, (y / CELL).floor() as i32)
}

impl Face {
    fn new(points: &[Vec3]) -> Self {
        let mut map = HashMap::new();
        for point in points {
            let (i, j) = square(point.x, point.y);
            // Small gaps between the points are closed.
            for i in i - 1..=i + 1 {
                for j in j - 1..=j + 1 {
                    let most = map.entry((i, j)).or_insert(f32::MIN);
                    *most = most.max(point.z);
                }
            }
        }
        Self(map)
    }

    fn at(&self, x: f32, y: f32) -> Option<f32> {
        self.0.get(&square(x, y)).copied()
    }

    /// How far the nearest of these points is before the face.
    fn gap(&self, points: impl Iterator<Item = Vec3>) -> Option<f32> {
        let gaps = points.filter_map(|p| self.at(p.x, p.y).map(|z| p.z - z));
        gaps.min_by(f32::total_cmp)
    }
}

/// The skin that one bone alone holds, as that bone carries it.
fn skin(model: &Model, rest: &Pose, hidden: &BTreeSet<usize>, node: usize) -> Vec<Vec3> {
    let mut held = vec![false; model.nodes.len()];
    held[node] = true;
    let back = rest.world[node].inverse();
    let found = points(model, rest, hidden, &held, (0.5, true));
    found.iter().map(|p| back.transform_point3(*p)).collect()
}

/// The angle that lays this part of a finger on the face.
fn lay(gaps: impl Iterator<Item = (i16, Option<f32>)>) -> i16 {
    let gaps: Vec<_> = gaps.collect();
    if gaps.iter().all(|(_, gap)| gap.is_none()) {
        return FREE;
    }
    let free = |gap: &Option<f32>| gap.is_none_or(|gap| gap >= -PRESS);
    // From the far side towards the face, up to where it would go into it.
    let mut found = None;
    let mut near = false;
    for (angle, gap) in &gaps {
        if free(gap) {
            found = Some(*angle);
            near |= gap.is_some();
        } else if found.is_some() {
            return found.unwrap_or(0);
        }
    }
    match found {
        Some(_) if !near => FREE,
        Some(angle) => angle.min(FREE),
        // In it however it is bent: as little as can be.
        None => {
            let deep = |gap: &Option<f32>| gap.unwrap_or(f32::MAX);
            let best = gaps.iter().max_by(|a, b| deep(&a.1).total_cmp(&deep(&b.1)));
            best.map_or(0, |best| best.0)
        }
    }
}

/// For `hands-over-face` the fingers and thumbs of both hands lie on the face.
pub(crate) fn wrap(
    model: &Model,
    rest: &Pose,
    hidden: &BTreeSet<usize>,
    name: &str,
    clip: &mut Clip,
) {
    if name != "hands-over-face" {
        return;
    }
    let Some(head) = bone(model, "head") else {
        return;
    };
    let held = carried(model, &["head"]);
    let face = Face::new(&points(model, rest, hidden, &held, (0.5, true)));
    let mut whole = Key::default();
    for key in &mut clip.keys {
        for (name, turn) in &key.bones {
            whole.bones.retain(|(known, _)| known != name);
            whole.bones.push((name.clone(), *turn));
        }
        let mut pose = posed(model, rest, &whole);
        // From where the pose has a point to where it is on the face of the file.
        let back: Mat4 = rest.world[head] * pose.world[head].inverse();
        let inwards = back
            .inverse()
            .transform_vector3(-Vec3::Z)
            .normalize_or_zero();
        for (side, out) in [("left", 1.0), ("right", -1.0)] {
            for finger in FINGERS {
                let names = JOINTS.map(|joint| format!("{side}{finger}{joint}"));
                let [Some(a), Some(b), Some(c)] = names.each_ref().map(|name| bone(model, name))
                else {
                    continue;
                };
                for (at, node) in [a, b, c].into_iter().enumerate() {
                    // This part and all beyond it, so no joint leaves a tip inside the face.
                    let own: Vec<Vec3> = [a, b, c][at..]
                        .iter()
                        .flat_map(|&part| {
                            let points = skin(model, rest, hidden, part).into_iter();
                            points.map(move |p| (part, p))
                        })
                        .map(|(part, p)| pose.world[part].transform_point3(p))
                        .collect();
                    let along = if at == 2 {
                        pose.position(c) - pose.position(b)
                    } else {
                        pose.position([a, b, c][at + 1]) - pose.position(node)
                    };
                    let Some(axis) = along.cross(inwards).try_normalize() else {
                        continue;
                    };
                    let joint = pose.position(node);
                    let gaps = (BEND[at].0..=BEND[at].1).map(|angle| {
                        let turn = Quat::from_axis_angle(axis, f32::from(angle).to_radians());
                        let gap = face.gap(
                            own.iter()
                                .map(|now| back.transform_point3(joint + turn * (*now - joint))),
                        );
                        (angle, gap)
                    });
                    let angle = f32::from(lay(gaps)).to_radians();
                    pose.turn(model, node, Quat::from_axis_angle(axis, angle));
                }
                keep(model, rest, &pose, key, [a, b, c], names);
            }
            let eye = bone(model, &format!("{side}Eye")).map(|node| rest.position(node));
            let (Some(eye), Some(thumb)) = (eye, chain(model, rest, side, THUMB)) else {
                continue;
            };
            let (x, y) = (eye.x + CHEEK.0 * out, eye.y - CHEEK.1);
            let Some(z) = face.at(x, y) else {
                continue;
            };
            let cheek = back.inverse().transform_point3(Vec3::new(x, y, z + PAD));
            reach(model, &mut pose, thumb, cheek);
            let names = THUMB.map(|joint| format!("{side}{joint}"));
            keep(model, rest, &pose, key, thumb.joints, names);
        }
    }
}
