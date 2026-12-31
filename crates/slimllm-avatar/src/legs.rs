//! Feet that stay where they are while the hips move: the knees give way.

use glam::{Quat, Vec3};

use crate::model::Model;
use crate::pose::Pose;

/// A leg is never quite straight; that would lock the knee.
const LONGEST: f32 = 0.9995;

struct Leg {
    hip: usize,
    knee: usize,
    foot: usize,
}

fn legs(model: &Model) -> impl Iterator<Item = Leg> + '_ {
    ["left", "right"].into_iter().filter_map(|side| {
        let bone = |name: &str| model.bones.get(&format!("{side}{name}")).copied();
        Some(Leg {
            hip: bone("UpperLeg")?,
            knee: bone("LowerLeg")?,
            foot: bone("Foot")?,
        })
    })
}

/// From the hip to the ground, in metres; `None` without legs.
pub fn length(model: &Model, pose: &Pose) -> Option<f32> {
    let leg = legs(model).next()?;
    let at = |node| pose.position(node);
    Some(at(leg.hip).distance(at(leg.knee)) + at(leg.knee).distance(at(leg.foot)))
}

/// Puts the feet back where they are in `rest`, after the hips were moved.
pub fn plant(model: &Model, rest: &Pose, pose: &mut Pose) {
    let long = |leg: &Leg| {
        let [hip, knee, foot] = [leg.hip, leg.knee, leg.foot].map(|node| rest.position(node));
        (hip.distance(knee), knee.distance(foot))
    };
    // As low as the leg that has to reach furthest needs.
    let mut drop = 0.0_f32;
    for leg in legs(model) {
        let (thigh, shin) = long(&leg);
        let way = pose.position(leg.hip) - rest.position(leg.foot);
        let most = (thigh + shin) * LONGEST;
        let beside = way.x * way.x + way.z * way.z;
        drop = drop.max(way.y - (most * most - beside).max(0.0).sqrt());
    }
    if let Some(&hips) = model.bones.get("hips") {
        pose.shift(model, hips, Vec3::NEG_Y * drop);
        pose.update(model);
    }
    for leg in legs(model) {
        let (thigh, shin) = long(&leg);
        let (hip, foot) = (pose.position(leg.hip), rest.position(leg.foot));
        let way = foot - hip;
        let far = way.length().clamp(
            (thigh - shin).abs() * 1.001 + 1e-4,
            (thigh + shin) * LONGEST,
        );
        let Some(down) = way.try_normalize() else {
            continue;
        };
        // Knees bend the way they already do in the file, and forward.
        let straight = rest.position(leg.foot) - rest.position(leg.hip);
        let own = rest.position(leg.knee) - rest.position(leg.hip);
        let own = own - own.project_onto_normalized(straight.normalize_or(Vec3::NEG_Y));
        let to = own + Vec3::Z * (0.03 * (thigh + shin));
        let to = (to - to.project_onto_normalized(down)).normalize_or(Vec3::Z);
        let part = (thigh * thigh + far * far - shin * shin) / (2.0 * thigh * far);
        let part = part.clamp(-1.0, 1.0);
        let knee = hip + (down * part + to * (1.0 - part * part).sqrt()) * thigh;
        let point = |pose: &mut Pose, node: usize, end: usize, target: Vec3| {
            let from = (pose.position(end) - pose.position(node)).try_normalize();
            let to = (target - pose.position(node)).try_normalize();
            if let (Some(from), Some(to)) = (from, to) {
                pose.turn(model, node, Quat::from_rotation_arc(from, to));
            }
        };
        point(pose, leg.hip, leg.knee, knee);
        point(pose, leg.knee, leg.foot, foot);
        let turn = |pose: &Pose| pose.world[leg.foot].to_scale_rotation_translation().1;
        let back = turn(rest) * turn(pose).inverse();
        pose.turn(model, leg.foot, back);
    }
}
