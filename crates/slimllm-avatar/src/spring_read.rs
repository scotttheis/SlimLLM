//! Reads hair and cloth out of both VRM versions. What makes no sense is left out.

use glam::Vec3;
use serde_json::Value;

use crate::json::Root;
use crate::model::Model;
use crate::pose::Pose;
use crate::spring::{Collider, Joint, Springs};

/// The end of the last bone of an old chain, in metres.
const LAST: f32 = 0.07;
/// Files give cloth and hair hardly any weight, because games throw them about all the time.
/// Standing still, a coat would keep the shape it was made in. So whatever has weight in the
/// file gets more of it here, and swings on for longer. What has none keeps its shape.
const CLOTH_WEIGHT: f32 = 4.0;
const HAIR_WEIGHT: f32 = 3.0;
const LOOSER: f32 = 0.3;
const HAIR_STIFFNESS: f32 = 0.45;
/// How far one bone swings at most, in radians: shaken hard, hair stays under its hood and a
/// coat does not fold over.
const HAIR_WIDEST: f32 = 0.2;
const CLOTH_WIDEST: f32 = 0.5;

fn index(value: &Value, below: usize) -> Option<usize> {
    let at = usize::try_from(value.as_u64()?).ok()?;
    (at < below).then_some(at)
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

/// A number from 0 to `most`.
fn number(value: &Value, otherwise: f32, most: f32) -> f32 {
    let number = value.as_f64().map_or(otherwise, |number| number as f32);
    if number.is_finite() {
        number.clamp(0.0, most)
    } else {
        otherwise
    }
}

fn three(value: &Value) -> Option<Vec3> {
    let part = |i: usize, name: &str| {
        let part = value.get(i).or_else(|| value.get(name))?;
        Some(part.as_f64()? as f32).filter(|part| part.is_finite())
    };
    Some(Vec3::new(part(0, "x")?, part(1, "y")?, part(2, "z")?))
}

/// Fills in `model.springs`; bones and their names are already there.
pub fn read(root: &Root, model: &mut Model) {
    let new = &root.extensions["VRMC_springBone"];
    let mut springs = if new.is_object() {
        read_new(new, model)
    } else {
        read_old(&root.extensions["VRM"]["secondaryAnimation"], model)
    };
    let mut place = vec![0; model.nodes.len()];
    for (at, &node) in model.order.iter().enumerate() {
        place[node] = at;
    }
    springs.joints.sort_by_key(|joint| place[joint.node]);
    // A bone hangs in one chain only.
    springs.joints.dedup_by_key(|joint| joint.node);
    for joint in &mut springs.joints {
        loosen(joint, model);
    }
    model.springs = springs;
}

pub(crate) fn loosen(joint: &mut Joint, model: &Model) {
    let above = std::iter::successors(Some(joint.node), |&node| model.nodes[node].parent);
    let named = |node| model.bones.iter().find(|(_, bone)| **bone == node);
    let holder = above
        .filter_map(named)
        .map(|(name, _)| name.as_str())
        .next();
    let hair = matches!(holder, Some("head" | "neck"));
    joint.widest = if hair { HAIR_WIDEST } else { CLOTH_WIDEST };
    if joint.gravity == Vec3::ZERO {
        return;
    }
    if hair {
        joint.gravity *= HAIR_WEIGHT;
        joint.stiffness *= HAIR_STIFFNESS;
    } else {
        joint.gravity *= CLOTH_WEIGHT;
    }
    joint.drag *= LOOSER;
}

fn read_new(from: &Value, model: &Model) -> Springs {
    let nodes = model.nodes.len();
    let rest = Pose::rest(model);
    // Kept in place, so that the numbers of the others stay right.
    let colliders: Vec<Option<Collider>> = list(&from["colliders"])
        .iter()
        .map(|collider| {
            let shape = &collider["shape"];
            let ball = shape["sphere"].is_object();
            let shape = &shape[if ball { "sphere" } else { "capsule" }];
            let at = three(&shape["offset"]).unwrap_or_default();
            Some(Collider {
                node: index(&collider["node"], nodes)?,
                from: at,
                to: if ball {
                    at
                } else {
                    three(&shape["tail"]).unwrap_or(at)
                },
                radius: number(&shape["radius"], 0.0, 10.0),
            })
        })
        .collect();
    let groups = list(&from["colliderGroups"]);
    let mut out = Springs::default();
    if let Some(first) = groups.first() {
        let first = list(&first["colliders"]).iter();
        let first = first.filter_map(|collider| index(collider, colliders.len()));
        out.body = first.filter(|&at| colliders[at].is_some()).collect();
    }
    for spring in list(&from["springs"]) {
        let hits = list(&spring["colliderGroups"]).iter();
        let hits = hits
            .filter_map(|group| groups.get(index(group, groups.len())?))
            .flat_map(|group| list(&group["colliders"]))
            .filter_map(|collider| index(collider, colliders.len()))
            .filter(|&collider| colliders[collider].is_some())
            .collect();
        out.groups.push(hits);
        let joints = list(&spring["joints"]);
        for pair in joints.windows(2) {
            let [Some(node), Some(end)] = [&pair[0], &pair[1]].map(|j| index(&j["node"], nodes))
            else {
                continue;
            };
            let mut above = std::iter::successors(Some(end), |&n| model.nodes[n].parent).skip(1);
            if !above.any(|above| above == node) {
                continue;
            }
            let joint = &pair[0];
            let down = three(&joint["gravityDir"]).unwrap_or(Vec3::NEG_Y);
            out.joints.push(Joint {
                node,
                tail: rest.world[node]
                    .inverse()
                    .transform_point3(rest.position(end)),
                stiffness: number(&joint["stiffness"], 1.0, 100.0),
                gravity: down.normalize_or_zero() * number(&joint["gravityPower"], 0.0, 100.0),
                drag: number(&joint["dragForce"], 0.5, 1.0),
                radius: number(&joint["hitRadius"], 0.0, 10.0),
                widest: 0.0,
                center: index(&spring["center"], nodes),
                hits: out.groups.len() - 1,
                outfit: None,
                lies: None,
            });
        }
    }
    // Nobody asks for the ones that are missing.
    out.colliders = colliders
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect();
    out
}

fn read_old(from: &Value, model: &Model) -> Springs {
    let nodes = model.nodes.len();
    let mut children = vec![Vec::new(); nodes];
    for (at, node) in model.nodes.iter().enumerate() {
        if let Some(parent) = node.parent {
            children[parent].push(at);
        }
    }
    let mut out = Springs::default();
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for group in list(&from["colliderGroups"]) {
        let mut own = Vec::new();
        if let Some(node) = index(&group["node"], nodes) {
            for ball in list(&group["colliders"]) {
                // These offsets are written for Unity, whose Z points the other way.
                let at = three(&ball["offset"]).unwrap_or_default() * Vec3::new(1.0, 1.0, -1.0);
                own.push(out.colliders.len());
                out.colliders.push(Collider {
                    node,
                    from: at,
                    to: at,
                    radius: number(&ball["radius"], 0.0, 10.0),
                });
            }
        }
        groups.push(own);
    }
    out.body = groups.first().cloned().unwrap_or_default();
    for group in list(&from["boneGroups"]) {
        let hits = list(&group["colliderGroups"]).iter();
        let hits = hits.filter_map(|hit| groups.get(index(hit, groups.len())?));
        out.groups.push(hits.flatten().copied().collect());
        let down = three(&group["gravityDir"]).unwrap_or(Vec3::NEG_Y);
        let mut open: Vec<usize> = list(&group["bones"])
            .iter()
            .filter_map(|bone| index(bone, nodes))
            .collect();
        while let Some(node) = open.pop() {
            open.extend(&children[node]);
            let own = model.nodes[node].rest.translation;
            let tail = children[node].first().map_or_else(
                || own.normalize_or(Vec3::NEG_Y) * LAST,
                |&child| model.nodes[child].rest.translation,
            );
            out.joints.push(Joint {
                node,
                tail,
                // Spelled like this in every old file.
                stiffness: number(&group["stiffiness"], 1.0, 100.0),
                gravity: down.normalize_or_zero() * number(&group["gravityPower"], 0.0, 100.0),
                drag: number(&group["dragForce"], 0.5, 1.0),
                radius: number(&group["hitRadius"], 0.0, 10.0),
                widest: 0.0,
                center: index(&group["center"], nodes),
                hits: out.groups.len() - 1,
                outfit: None,
                lies: None,
            });
        }
    }
    out
}
